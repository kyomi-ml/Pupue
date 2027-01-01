//! WGC integration fixture. A small non-activating window renders only
//! synthetic colour bars. No display, audio endpoint or microphone is opened.
use anyhow::{ensure, Context, Result};
use silune_studio::{
    audio::{Mixer, Strip, BLOCK},
    capture::Target,
    input::VideoInput,
    mf::MediaRuntime,
    mux::Movie,
    pattern,
    session::{Pipeline, Session},
    video::{ticks, Acceleration, Video, RATE},
};
use std::{
    path::PathBuf,
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};
mod common;
use common::display;
use windows::Win32::{Foundation::*, UI::WindowsAndMessaging::*};
fn record(
    path: PathBuf,
    target: Target,
    pipeline: Pipeline,
    seconds: u32,
    fast_poll: bool,
) -> Result<()> {
    let mut input = VideoInput::timed(&pipeline, target, fast_poll)?;
    let v = pipeline.config();
    let mut session = Session::new(
        pipeline,
        Mixer::new(vec![Strip::new("Test 1"), Strip::new("Test 2")], true)?,
        Movie::create(&path)?,
    )?;
    let first = input.frame(&session.pipeline)?;
    let now = Instant::now();
    let mut signals = [[0.0; BLOCK]; 2];
    let mut slow = 0;
    for i in 0..u64::from(seconds) * u64::from(v.fps) {
        let t = Duration::from_nanos(ticks(i, v.fps) as u64 * 100);
        if let Some(wait) = t.checked_sub(now.elapsed()) {
            thread::sleep(wait);
        }
        if now.elapsed().saturating_sub(t) > Duration::from_secs_f64(1.0 / v.fps as f64) {
            slow += 1;
        }
        while ticks(session.position(), RATE) < ticks(i + 1, v.fps) {
            pattern::pulse(session.position(), 0, &mut signals[0]);
            pattern::pulse(session.position(), 1, &mut signals[1]);
            session.audio(&[Some(&signals[0]), Some(&signals[1])])?;
        }
        let sample = if i == 0 {
            first.clone()
        } else {
            input.frame(&session.pipeline)?
        };
        session.frame(i, &sample)?;
    }
    let movie = session.finish()?;
    println!(
        "WGC received {}, encoded {} in {:.3}s, {} deadlines late by over one frame",
        input.received(),
        movie.frames(),
        now.elapsed().as_secs_f64(),
        slow
    );
    ensure!(
        input.received() > 1 && movie.frames() == u64::from(seconds) * u64::from(v.fps),
        "Frame count"
    );
    Ok(())
}

fn main() -> Result<()> {
    let _mf = MediaRuntime::start()?;
    let mut args = std::env::args_os().skip(1);
    let path = PathBuf::from(args.next().context("Output path")?);
    let sw = args.next().as_deref() == Some(std::ffi::OsStr::new("sw"));
    let v = if sw {
        Video {
            width: 640,
            height: 360,
            kbps: 3000,
            fps: 30,
            encoder: Acceleration::Software,
        }
    } else {
        Video::default()
    };
    let adapters = silune_studio::gpu::adapters()?;
    let pipeline = match std::env::var("SILUNE_FIXTURE_ADAPTER") {
        Ok(index) => {
            ensure!(!sw, "Use a hardware profile for an explicit adapter");
            let index: usize = index.parse().context("Expected an adapter index")?;
            let card = adapters.get(index).context("Unknown adapter index")?.card;
            Pipeline::selected(v, None, Some(card))?
        }
        Err(std::env::VarError::NotPresent) => {
            let preferred = adapters
                .into_iter()
                .find(|a| a.outputs == 0)
                .map(|a| a.luid);
            Pipeline::create(v, preferred)?
        }
        Err(e) => return Err(e.into()),
    };
    let seconds = args
        .next()
        .map(|n| n.to_string_lossy().parse::<u32>())
        .transpose()?
        .unwrap_or(6);
    ensure!((1..=3600).contains(&seconds), "Duration out of bounds");
    let fast_poll = args.next().as_deref() == Some(std::ffi::OsStr::new("double"));
    println!("Using {}, fast_poll={fast_poll}", pipeline.description());
    let (tx, rx) = mpsc::sync_channel(1);
    let thread = thread::spawn(move || display(tx));
    let handle = rx.recv_timeout(Duration::from_secs(3))?;
    let result = record(
        path,
        Target::Window {
            handle,
            pid: std::process::id(),
        },
        pipeline,
        seconds,
        fast_poll,
    );
    // SAFETY: the fixture thread closes only its own window.
    unsafe {
        PostMessageW(Some(HWND(handle as _)), WM_CLOSE, WPARAM(0), LPARAM(0))?;
    }
    thread
        .join()
        .map_err(|_| anyhow::anyhow!("Window thread failed"))??;
    result
}
