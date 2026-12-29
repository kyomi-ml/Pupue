//! Strict per-device smoke test. No fallback, microphone, system audio or live desktop.
use anyhow::{ensure, Context, Result};
use serde_json::json;
use silune_studio::{
    gpu::{adapters, Card},
    mf::MediaRuntime,
    mux::Movie,
    session::{reference, Pipeline},
    video::Video,
};
use std::path::{Path, PathBuf};

fn exercise(dir: &Path, card: Card, i: usize, v: Video) -> Result<String> {
    let name = format!("card-{i}.mp4");
    let pipe = Pipeline::selected(v, None, Some(card))?;
    let actual = pipe.hardware().context("Hardware required")?;
    ensure!(
        actual.device.adapter.card == card,
        "Unexpected adapter substitution"
    );
    println!("{} {}", card.brand(), pipe.description());
    let file = reference(pipe, 3, 3, Movie::create(&dir.join(&name))?)?;
    ensure!(file.frames() == u64::from(v.fps) * 3, "Incomplete output");
    Ok(name)
}
fn main() -> Result<()> {
    let _mf = MediaRuntime::start()?;
    let mut args = std::env::args_os().skip(1);
    let dir = PathBuf::from(args.next().context("Provide a new folder")?);
    std::fs::create_dir(&dir)?;
    let v = if args.next().is_some_and(|s| s == "720") {
        Video {
            width: 1280,
            height: 720,
            kbps: 7500,
            fps: 30,
            ..Video::default()
        }
    } else {
        Video::default()
    };
    let mut report = vec![];
    for (i, adapter) in adapters()?.into_iter().enumerate() {
        let card = adapter.card;
        let name = adapter.name;
        println!("Checking {} · {}", card.brand(), name);
        let result = exercise(&dir, card, i, v);
        if let Err(e) = &result {
            println!("Unavailable {name}: {e:#}");
        }
        report.push(json!({"brand":card.brand(),"name":name,"file":result.ok(),"video":v}));
    }
    std::fs::write(dir.join("report.json"), serde_json::to_vec_pretty(&report)?)?;
    Ok(())
}
