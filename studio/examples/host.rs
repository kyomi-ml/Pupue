//! Exercise the real packaged worker through its inherited pipes.
//! The WGC source is always our own silent, non-activating test window.
mod common;
use anyhow::{bail, ensure, Context, Result};
use silune_studio::{
    capture::Target,
    convert::Crop,
    recorder::Settings,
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

fn run(exe: &Path, path: PathBuf, mode: &str) -> Result<()> {
    let video = if mode == "hardware" {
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
            let mut client = Client::spawn(
                exe,
                Action::Snapshot {
                    target,
                    crop,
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
            target,
            sources,
            video,
            adapter: None,
            mix_only: false,
            crop,
            cursor: false,
        };
        Action::Start {
            settings,
            path: path.clone(),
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
    loop {
        let msg = next(&mut client)?;
        match msg.body {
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
                if mode == "close" {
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
    let mut args = std::env::args_os().skip(1);
    let exe = PathBuf::from(args.next().context("Silune.exe")?).canonicalize()?;
    let path = std::path::absolute(PathBuf::from(args.next().context("Movie path")?))?;
    let mode = args
        .next()
        .context("reference, hardware, software, close, snapshot, crop")?
        .to_string_lossy()
        .to_string();
    ensure!(
        matches!(
            mode.as_str(),
            "reference" | "hardware" | "software" | "close" | "snapshot" | "crop" | "switch"
        ),
        "Unknown mode"
    );
    run(&exe, path, &mode)
}
