//! One long-lived client process, one real media worker per synthetic clip.
//! Run via scripts/test_studio_cycles.py for independent decoding and isolation.
use anyhow::{bail, ensure, Context, Result};
use silune_studio::{
    recorder::{Settings, Stats},
    scenes::{Book, Edit, Media},
    video::{Acceleration, Video},
    worker::{Action, Client, Event},
};
use std::{
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};
use windows::Win32::System::{
    ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX},
    Threading::{GetCurrentProcess, GetProcessHandleCount},
};

fn settings(rgb: u32) -> Result<Settings> {
    let mut book = Book::default();
    book.change(Edit::Add {
        name: "Solid".into(),
        media: Media::Color { rgb },
    })?;
    let scene = book.program()?;
    ensure!(scene.inputs()? == (0, 0) && scene.draws()?.len() == 1);
    Ok(Settings {
        capture: Default::default(),
        display_key: None,
        crop_size: None,
        video: Video {
            width: 320,
            height: 180,
            fps: 30,
            kbps: 1000,
            encoder: Acceleration::Software,
        },
        scene: Some(Box::new(scene)),
        target: None,
        crop: None,
        cursor: false,
        sources: vec![],
        mix_only: false,
        adapter: None,
        gpu: None,
        headphones: None,
        overlay: Default::default(),
    })
}

fn record(worker: &Path, path: &Path, rgb: u32) -> Result<(u32, Stats)> {
    let begin = Instant::now();
    let mut client = Client::spawn(
        worker,
        Action::Start {
            path: path.into(),
            settings: settings(rgb)?,
        },
    )?;
    let mut started = false;
    let mut stop = None;
    let saved = loop {
        ensure!(begin.elapsed() < Duration::from_secs(20), "Worker timeout");
        let Some(msg) = client.poll()? else {
            thread::sleep(Duration::from_millis(5));
            continue;
        };
        match msg.body {
            Event::Started {
                adapter, tracks, ..
            } if !started && msg.seq == 1 => {
                ensure!(
                    adapter.is_none() && tracks.is_empty(),
                    "Expected silent software video"
                );
                started = true;
            }
            Event::State { stats } if started && msg.seq == 0 => {
                if stats.frames >= 3 && stop.is_none() {
                    stop = Some(client.command(Action::Stop)?);
                }
            }
            Event::Saved {
                path: file,
                stats,
                warning,
            } if stop == Some(msg.seq) => {
                ensure!(warning.is_none(), "Recording warning: {warning:?}");
                ensure!(file == path && file.is_file() && stats.frames >= 3);
                break stats;
            }
            other => bail!("Unexpected event: {other:?}"),
        }
    };
    let exit = Instant::now();
    while !client.has_exited()? {
        ensure!(
            exit.elapsed() < Duration::from_secs(5),
            "Worker {} still running",
            client.pid()
        );
        thread::sleep(Duration::from_millis(5));
    }
    Ok((client.pid(), saved))
}

fn sample(cycle: u32, pid: u32, stats: Stats) -> Result<()> {
    let mut handles = 0;
    let mut memory = PROCESS_MEMORY_COUNTERS_EX {
        cb: size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
        ..Default::default()
    };
    // SAFETY: the pseudo-handle belongs to this process. The extended structure
    // begins with PROCESS_MEMORY_COUNTERS and cb covers its full allocation.
    unsafe {
        let host = GetCurrentProcess();
        GetProcessHandleCount(host, &mut handles)?;
        GetProcessMemoryInfo(host, std::ptr::from_mut(&mut memory).cast(), memory.cb)?;
    }
    println!(
        "{}",
        serde_json::json!({
            "cycle":cycle, "exited_pid":pid, "frames":stats.frames, "missed":stats.missed,
            "host_handles":handles, "host_private":memory.PrivateUsage
        })
    );
    Ok(())
}

fn main() -> Result<()> {
    let mut args = std::env::args_os().skip(1);
    let worker = PathBuf::from(args.next().context("Worker executable")?).canonicalize()?;
    let output = std::path::absolute(PathBuf::from(args.next().context("New directory")?))?;
    let count = args
        .next()
        .context("Cycle count")?
        .to_string_lossy()
        .parse::<u32>()?;
    ensure!(worker.is_file() && (1..=100).contains(&count) && args.next().is_none());
    std::fs::create_dir(&output)?;
    sample(0, 0, Stats::default())?;
    for cycle in 1..=count {
        let path = output.join(format!("{cycle:03}.mp4"));
        let rgb = 0xff0000 >> (8 * ((cycle - 1) % 3));
        let (pid, stats) = record(&worker, &path, rgb).with_context(|| format!("Cycle {cycle}"))?;
        sample(cycle, pid, stats)?;
    }
    Ok(())
}
