//! Encode a continuous clock with three independent tones. Exercise the
//! real codec, output queue and fast cut, without opening any devices.
use anyhow::{ensure, Context, Result};
use silune_studio::{
    mf::MediaRuntime,
    replay::{sidecar, Metadata, Options, Outputs, Storage},
    session::{reference_with, Pipeline},
    video::{ticks, Acceleration, Video},
};
use std::path::PathBuf;
fn main() -> Result<()> {
    let _mf = MediaRuntime::start()?;
    let mut args = std::env::args_os().skip(1);
    let folder = PathBuf::from(args.next().context("Output folder")?);
    std::fs::create_dir(&folder)?;
    let storage = match args.next().context("ssd or ram")?.to_str() {
        Some("ram") => Storage::Ram,
        Some("ssd") => Storage::Ssd,
        _ => anyhow::bail!("Select ram or ssd"),
    };
    let hw = args.next().as_deref() == Some(std::ffi::OsStr::new("hw"));
    let v = if hw {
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
    let full = args.next().as_deref() != Some(std::ffi::OsStr::new("only"));
    let path = folder.join("session.mp4");
    let opts = Options {
        storage,
        seconds: 15,
        also_record: full,
    };
    let pipe = Pipeline::create(v, None)?;
    let out = Outputs::open(&path, v, 4, Some(opts))?;
    let fps = u64::from(v.fps);
    println!("{} {storage:?} full={full}", pipe.description());
    let mut output = reference_with(pipe, 22, 3, out, |o, i| {
        let at = ticks(i, v.fps) as u64;
        if [fps * 2, fps * 9, fps * 17, fps * 20].contains(&i) {
            o.mark(at)?;
        }
        if i == 18 * fps + fps / 2 {
            for n in 1..=20 {
                o.save(n, folder.join(format!("clip-{n:02}.mp4")), 15, at)?;
            }
        }
        if i == 22 * fps {
            o.save(21, folder.join("tail.mp4"), 15, at)?;
        }
        Ok(())
    })?;
    ensure!(path.exists() == full);
    ensure!(output.warning.is_none());
    let mut received = std::collections::BTreeSet::new();
    while let Some(done) = output.completed() {
        ensure!(received.insert(done.seq));
        let c = done.result?;
        ensure!(c.warning.is_none());
        let meta: Metadata = serde_json::from_slice(&std::fs::read(sidecar(&c.path))?)?;
        ensure!(
            c.markers == if done.seq == 21 { 3 } else { 2 },
            "Unexpected markers {:#?}",
            meta.markers_ms
        );
        ensure!(
            c.end_ms == if done.seq == 21 { 22_000 } else { 18_500 },
            "End {}ms",
            c.end_ms
        );
        ensure!(
            (15_000..=17_000).contains(&(c.end_ms - c.start_ms)),
            "Unexpected clip range: {c:?}"
        );
        if done.seq == 1 || done.seq == 21 {
            println!("{c:?}");
        }
    }
    ensure!(received.len() == 21 && output.pending() == 0);
    ensure!(std::fs::read_dir(&folder)?.count() == if full { 44 } else { 42 });
    println!("PASS 20 concurrent requests + final partial GOP, all files published");
    Ok(())
}
