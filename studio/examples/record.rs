use anyhow::{Context, Result};
use silune_studio::{
    mf,
    mux::Movie,
    session::{reference, Pipeline},
    video::{Acceleration, Video},
};
use std::path::PathBuf;
fn main() -> Result<()> {
    let _mf = mf::MediaRuntime::start()?;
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
    let p = Pipeline::create(v, None)?;
    let seconds = args
        .next()
        .map(|n| n.to_string_lossy().parse::<u32>())
        .transpose()?
        .unwrap_or(6);
    println!("Using {}", p.description());
    let now = std::time::Instant::now();
    let output = reference(p, seconds, 3, Movie::create(&path)?)?;
    println!(
        "Finished {} frames, {} fragments in {:.2}s",
        output.frames(),
        output.fragments(),
        now.elapsed().as_secs_f64()
    );
    Ok(())
}
