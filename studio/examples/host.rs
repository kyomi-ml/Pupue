//! Exercise the real packaged worker through its inherited pipes.
//! The WGC source is always our own silent, non-activating test window.
mod common;
use anyhow::{bail, ensure, Context, Result};
use silune_studio::{
    capture::Target,
    convert::Crop,
    recorder::Settings,
    replay::{Options, Storage},
    video::{Acceleration, Video},
    wasapi::{Endpoint, Source},
    worker::{Action, Client, Event, Message},
};
use std::{
    path::{Path, PathBuf},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};
use windows::Win32::{Foundation::*, UI::WindowsAndMessaging::*};

struct Window {
    handle: usize,
    thread: Option<thread::JoinHandle<Result<()>>>,
}

impl Window {
    fn new() -> Result<Self> {
        let (tx, rx) = mpsc::sync_channel(1);
        let thread = thread::spawn(move || common::display(tx));
        let handle = rx.recv_timeout(Duration::from_secs(3))?;
        Ok(Self {
            handle,
            thread: Some(thread),
        })
    }
}
impl Drop for Window {
    fn drop(&mut self) {
        // SAFETY: the fixture thread closes only its own window.
        unsafe {
            let _ = PostMessageW(Some(HWND(self.handle as _)), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn next(client: &mut Client) -> Result<Message<Event>> {
    let t = Instant::now();
    loop {
        if let Some(msg) = client.poll()? {
            if let Event::Failed { reason } = msg.body {
                bail!("Worker failed: {reason}");
            }
            return Ok(msg);
        }
        ensure!(t.elapsed() < Duration::from_secs(30), "No response");
        thread::sleep(Duration::from_millis(5));
    }
}

fn run(exe: &Path, path: PathBuf, mode: &str, seconds: u32) -> Result<()> {
    let ms = u64::from(seconds) * 1000;
    let replay = matches!(mode, "replay" | "combined");
    let video = if matches!(mode, "hardware" | "combined" | "grid-gpu") {
        Video::default()
    } else {
        Video {
            width: 640,
            height: 360,
            kbps: 3000,
            fps: 30,
            encoder: Acceleration::Software,
        }
    };
    let mut w = None;
    let cmd = if mode == "reference" {
        Action::Reference {
            video,
            gpu: None,
            path: path.clone(),
            seconds: 6,
        }
    } else {
        let win = Window::new()?;
        let pid = std::process::id();
        let target = Target::Window {
            handle: win.handle,
            pid,
        };
        let crop = if mode == "switch" {
            Some(Crop {
                x: 82,
                y: 10,
                width: 72,
                height: 40,
            })
        } else {
            matches!(mode, "crop" | "snapshot").then_some(Crop {
                x: 82,
                y: 10,
                width: 156,
                height: 88,
            })
        };
        if mode == "snapshot" {
            use base64::{engine::general_purpose::STANDARD, Engine};
            let image =
                thread::spawn(move || silune_studio::snapshot::preview(target, crop, false))
                    .join()
                    .map_err(|_| anyhow::anyhow!("preview thread exited"))??;
            let bytes = STANDARD.decode(
                image
                    .strip_prefix("data:image/jpeg;base64,")
                    .context("preview MIME")?,
            )?;
            ensure!(bytes.starts_with(&[0xff, 0xd8]) && bytes.ends_with(&[0xff, 0xd9]));
            let mut jpeg = std::fs::File::create_new(path.with_extension("jpg"))?;
            std::io::Write::write_all(&mut jpeg, &bytes)?;
            println!("WGC preview {} bytes", bytes.len());
            let mut client = Client::spawn(
                exe,
                Action::Snapshot {
                    target,
                    crop,
                    guard: Default::default(),
                    cursor: false,
                    path: path.clone(),
                },
            )?;
            let msg = next(&mut client)?;
            ensure!(
                matches!(msg.body,Event::Image{path:ref saved,width:156,height:88} if *saved==path),
                "Incorrect screenshot: {:?}",
                msg.body
            );
            let until = Instant::now() + Duration::from_secs(5);
            while !client.has_exited()? {
                ensure!(Instant::now() < until, "Screenshot worker did not exit");
                thread::sleep(Duration::from_millis(20));
            }
            println!("PNG 156×88 · worker exited");
            return Ok(());
        }
        w = Some(win);
        let sources = vec![Source::new("Test process", Endpoint::Application { pid })];
        let settings = Settings {
            capture: Default::default(),
            display_key: None,
            crop_size: None,
            overlay: silune_studio::overlay::Options {
                camera: (mode == "camera-lost").then_some([255; 32]),
                ..Default::default()
            },
            target: Some(target),
            scene: if matches!(mode, "grid" | "grid-gpu") {
                Some(Box::new(shared_grid()?))
            } else {
                None
            },
            sources,
            video,
            adapter: None,
            gpu: None,
            mix_only: false,
            headphones: None,
            crop,
            cursor: false,
        };
        if replay {
            Action::Buffered {
                settings,
                path: path.clone(),
                options: Options {
                    seconds,
                    storage: if mode == "combined" {
                        Storage::Ssd
                    } else {
                        Storage::Ram
                    },
                    also_record: mode == "combined",
                },
            }
        } else {
            Action::Start {
                settings,
                path: path.clone(),
            }
        }
    };
    let mut client = Client::spawn(exe, cmd)?;
    let start = next(&mut client)?;
    ensure!(
        start.seq == 1 && matches!(start.body, Event::Started { .. }),
        "Not started"
    );
    println!("Worker {} started: {:?}", client.pid(), start.body);
    let mut stage = 0;
    let mut second = None;
    let mut paused = 0;
    let mut expected = 0;
    let mut completed = 0;
    let mut missing_camera = false;
    let mut requests = std::collections::BTreeMap::new();
    loop {
        let msg = next(&mut client)?;
        match msg.body {
            Event::ClipSaved { clip } if replay => {
                println!("Clip: {clip:?}");
                ensure!(requests.remove(&msg.seq).as_ref() == Some(&clip.path));
                ensure!(clip.warning.is_none() && clip.markers == 1 && clip.path.is_file());
                ensure!((ms..=ms + 2_000).contains(&(clip.end_ms - clip.start_ms)));
                completed += 1;
            }
            Event::Ended { stats, warning } if mode == "replay" => {
                ensure!(warning.is_none() && stats.disconnected.is_empty() && !path.exists());
                ensure!(completed == 2 && msg.seq == expected && stats.markers == 1);
                println!("Replay only: {stats:?}");
                break;
            }
            Event::Saved {
                path: actual,
                stats,
                warning,
            } => {
                println!("Completed: {stats:?}, {warning:?}");
                ensure!(
                    path == actual && path.is_file() && stats.frames > 0,
                    "Invalid output"
                );
                if mode == "camera-lost" {
                    ensure!(
                        stats.camera_lost && !stats.camera,
                        "Missing camera failure after finalization"
                    );
                }
                if mode == "combined" {
                    ensure!(warning.is_none() && stats.disconnected.is_empty());
                    ensure!(completed == 2 && msg.seq == expected && stats.markers == 1);
                } else if mode == "close" {
                    ensure!(
                        warning.is_some() && stage == 1,
                        "Lost source was not reported"
                    );
                } else if mode != "reference" {
                    ensure!(
                        warning.is_none() && stage == 4 && msg.seq == expected,
                        "Incomplete recording"
                    );
                    ensure!(
                        stats.disconnected.is_empty() && stats.elapsed_ms < 5500,
                        "Audio lost or pause counted"
                    );
                } else {
                    ensure!(stats.frames == 180 && msg.seq == 1, "Invalid diagnostic");
                }
                break;
            }
            Event::State { stats } => {
                if mode == "camera-lost" {
                    ensure!(!stats.camera, "Unexpected camera activation");
                    missing_camera |= stats.camera_lost;
                }
                if replay {
                    match stage {
                        0 if stats.elapsed_ms >= ms - 6_000 => {
                            client.command(Action::Mark)?;
                            stage = 1;
                        }
                        1 | 2 if stats.elapsed_ms >= ms + 1_300 + (stage - 1) * 1_300 => {
                            let clip = path.with_extension(format!("{stage}.mp4"));
                            let seq = client.command(Action::Clip {
                                seconds,
                                path: clip.clone(),
                            })?;
                            requests.insert(seq, clip);
                            stage += 1;
                            if stage == 3 {
                                expected = client.command(Action::Stop)?;
                            }
                        }
                        _ => {}
                    }
                    continue;
                }
                if mode == "close" {
                    if stage == 0 && stats.elapsed_ms >= 2000 {
                        w.take();
                        stage = 1;
                    }
                    continue;
                }
                match stage {
                    0 if stats.elapsed_ms >= 1000 => {
                        expected = client.command(Action::Pause)?;
                        stage = 1;
                    }
                    1 if msg.seq == expected => {
                        ensure!(stats.paused, "Pause did not take effect");
                        paused = stats.elapsed_ms;
                        thread::sleep(Duration::from_millis(1200));
                        if mode == "switch" {
                            let win = Window::new()?;
                            let target = Target::Window {
                                handle: win.handle,
                                pid: std::process::id(),
                            };
                            second = Some(win);
                            expected = client.command(Action::Select {
                                target,
                                crop: Some(Crop {
                                    x: 164,
                                    y: 10,
                                    width: 72,
                                    height: 40,
                                }),
                            })?;
                            stage = 5;
                        } else {
                            expected = client.command(Action::Resume)?;
                            stage = 2;
                        }
                    }
                    5 if msg.seq == expected => {
                        ensure!(
                            stats.paused && stats.elapsed_ms == paused,
                            "Retarget changed the timeline"
                        );
                        w.take();
                        w = second.take();
                        expected = client.command(Action::Resume)?;
                        stage = 2;
                    }
                    2 if msg.seq == expected => {
                        ensure!(
                            !stats.paused && stats.elapsed_ms == paused,
                            "Pause changed timeline"
                        );
                        stage = 3;
                    }
                    3 if stats.elapsed_ms >= 4000 => {
                        if mode == "camera-lost" {
                            ensure!(missing_camera, "No camera failure was reported");
                        }
                        expected = client.command(Action::Stop)?;
                        stage = 4;
                    }
                    _ => {}
                }
            }
            e => bail!("Unexpected event: {e:?}"),
        }
    }
    let deadline = Instant::now() + Duration::from_secs(5);
    while !client.has_exited()? {
        ensure!(Instant::now() < deadline, "Media worker did not exit");
        thread::sleep(Duration::from_millis(20));
    }
    println!("Worker exited");
    Ok(())
}

fn main() -> Result<()> {
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--source")) {
        use std::io::{Read, Write};
        let window = Window::new()?;
        println!("{}", window.handle);
        std::io::stdout().flush()?;
        let _ = std::io::stdin().read_exact(&mut [0]);
        return Ok(());
    }
    let mut args = std::env::args_os().skip(1);
    let exe = PathBuf::from(args.next().context("Silune.exe")?).canonicalize()?;
    let path = std::path::absolute(PathBuf::from(args.next().context("Movie path")?))?;
    let mode = args
        .next()
        .context("reference, hardware, software, close, snapshot, crop, switch, replay, combined, grid, grid-gpu")?
        .to_string_lossy()
        .to_string();
    ensure!(
        matches!(
            mode.as_str(),
            "reference"
                | "hardware"
                | "software"
                | "close"
                | "snapshot"
                | "crop"
                | "switch"
                | "combined"
                | "grid"
                | "grid-gpu"
                | "camera-lost"
                | "replay"
        ),
        "Unknown mode"
    );
    let seconds = args
        .next()
        .map(|n| n.to_string_lossy().parse::<u32>())
        .transpose()?
        .unwrap_or(15);
    ensure!((15..=1200).contains(&seconds));
    run(&exe, path, &mode, seconds)
}

/// Ten separate scenes project one opt-in WGC target in a regular 5 by 2
/// mosaic. Only the fixture window in this process is ever eligible.
fn shared_grid() -> Result<silune_studio::scenes::Program> {
    use silune_studio::scenes::{Book, Edit, Item, Media, Pose, Program};
    let mut b = Book::default();
    b.change(Edit::Source {
        name: "Test pattern".into(),
        media: Media::Capture,
    })?;
    let id = b.active()?.sources.last().context("missing source")?.id;
    let mut scenes = Vec::new();
    for i in 0..10 {
        b.change(Edit::Scene {
            name: format!("Angle {i}"),
        })?;
        b.change(Edit::Place {
            item: Item::Source { id },
        })?;
        scenes.push(b.scene()?.id);
    }
    b.change(Edit::Scene {
        name: "Grid".into(),
    })?;
    for (i, id) in scenes.into_iter().enumerate() {
        b.change(Edit::Place {
            item: Item::Scene { id },
        })?;
        let tile = b.scene()?.layers.last().context("missing layer")?.id;
        b.change(Edit::Transform {
            id: tile,
            pose: Pose {
                x: (i % 5) as i32 * 2000,
                y: 1500 + (i / 5) as i32 * 5000,
                width: 2000,
                height: 2000,
                ..Default::default()
            },
        })?;
    }
    let p: Program = b.program()?;
    ensure!(p.inputs()? == (1, 0) && p.draws()?.len() == 10);
    Ok(p)
}
