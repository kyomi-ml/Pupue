use anyhow::{Context, Result};
use std::io::Write;
fn main() -> Result<()> {
    let mut args = std::env::args_os().skip(1);
    let path = args.next().context("Output BGRA path")?;
    let ru = args.next().as_deref() != Some(std::ffi::OsStr::new("en"));
    let scale = args
        .next()
        .map(|a| a.to_string_lossy().parse::<f32>())
        .transpose()?
        .unwrap_or(1.);
    let dir = tempfile::tempdir()?;
    let (w, h, pixels) = silune_studio::ui::preview(dir.path(), ru, scale, true)?;
    std::fs::File::create_new(path)?.write_all(&pixels)?;
    println!("{w}x{h}");
    Ok(())
}
