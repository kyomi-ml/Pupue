//! Device-independent reference samples, real H.264 and two separate AAC
//! inputs. No capture, audio endpoint or outgoing network connection.
use anyhow::{ensure, Context, Result};
use silune_studio::{
    mf::MediaRuntime,
    mux::Movie,
    session::{reference_with, Pipeline},
    video::Video,
};
use std::time::{Duration, Instant};
fn main() -> Result<()> {
    let _runtime = MediaRuntime::start()?;
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    ensure!(
        args.len() >= 2,
        "endurance <file> <seconds> [realtime] [width height fps bitrate]"
    );
    let number = |i: usize, d: u32| -> Result<u32> {
        Ok(args
            .get(i)
            .map(|s| s.to_string_lossy().parse::<u32>())
            .transpose()?
            .unwrap_or(d))
    };
    let seconds = number(1, 60)?;
    let realtime = args.get(2).is_some_and(|v| v == "realtime");
    let v = Video {
        width: number(3, 1920)?,
        height: number(4, 1080)?,
        fps: number(5, 60)?,
        kbps: number(6, 20000)?,
        ..Video::default()
    }
    .validate()?;
    let pipe = Pipeline::create(v, None)?;
    let hw = pipe.hardware().context("Hardware required")?;
    println!(
        "{} {} {}x{} at {}",
        hw.device.adapter.name,
        pipe.description(),
        v.width,
        v.height,
        v.fps
    );
    let movie = Movie::create(std::path::Path::new(&args[0]))?;
    let begin = Instant::now();
    let mut overdue = 0;
    let mut worst = 0;
    let file = reference_with(pipe, seconds, 2, movie, |_, frame| {
        let due = Duration::from_secs_f64(frame as f64 / f64::from(v.fps));
        let elapsed = begin.elapsed();
        if realtime {
            let lag = elapsed.saturating_sub(due);
            worst = worst.max(lag.as_micros());
            overdue += usize::from(lag > Duration::from_secs_f64(1. / f64::from(v.fps)));
            if due > elapsed {
                std::thread::sleep(due - elapsed);
            }
        }
        if frame % (u64::from(v.fps) * 60) == 0 {
            println!(
                "minute {} frames {frame}, overdue {overdue}, worst_us {worst}",
                frame / u64::from(v.fps) / 60
            );
        }
        Ok(())
    })?;
    ensure!(
        file.frames() == u64::from(v.fps) * u64::from(seconds),
        "Incomplete frame sequence"
    );
    println!(
        "PASS {} frames, {:.3} s, {:.2} fps, overdue {overdue}, worst_us {worst}",
        file.frames(),
        begin.elapsed().as_secs_f64(),
        file.frames() as f64 / begin.elapsed().as_secs_f64()
    );
    Ok(())
}
