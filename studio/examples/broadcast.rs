//! Timed loopback fixture. Never opens a device, microphone or user capture.
use anyhow::{ensure, Context, Result};
use silune_studio::{
    audio::{Mixer, Strip, BLOCK},
    live::Destination,
    mf::MediaRuntime,
    mux::Movie,
    pattern,
    session::{Pipeline, Session},
    video::{ticks, Acceleration, Video, RATE},
};
use std::path::Path;
use std::time::{Duration, Instant};

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    ensure!(
        args.len() >= 4,
        "broadcast path protocol port duration [extra] [hardware] [mute] [early]"
    );
    let port: u16 = args[2].parse()?;
    let seconds: u64 = args[3].parse()?;
    ensure!((2..=3600).contains(&seconds), "Invalid duration");
    let flag = |name| args[4..].iter().any(|arg| arg == name);
    let scheme = args[1].as_str();
    ensure!(
        matches!(scheme, "rtmp" | "rtmps" | "srt" | "none"),
        "Invalid protocol"
    );
    let srt = scheme == "srt";
    let target = Destination {
        address: format!(
            "{scheme}://127.0.0.1:{port}{}",
            if srt { "" } else { "/live" }
        ),
        key: "fixture".into(),
        passphrase: if srt && flag("encrypted") {
            "local-test-only".into()
        } else {
            String::new()
        },
        latency_ms: 120,
        kbps: flag("extra").then_some(1200),
        adaptive: flag("extra"),
        reconnect: !flag("once"),
        sound: !flag("mute"),
    };
    let _runtime = MediaRuntime::start()?;
    let v = Video {
        width: 640,
        height: 360,
        kbps: 3000,
        fps: 30,
        encoder: if flag("hardware") {
            Acceleration::Hardware
        } else {
            Acceleration::Software
        },
    };
    let pipeline = Pipeline::create(v, None)?;
    let mixer = Mixer::new(
        (1..=3)
            .map(|i| Strip::new(format!("Reference {i}")))
            .collect(),
        true,
    )?;
    let mut session = Session::new(pipeline, mixer, Movie::create(Path::new(&args[0]))?)?;
    let fps = u64::from(v.fps);
    let mut frame = vec![0; v.nv12_size()];
    let mut signals = [[0.0; BLOCK]; 3];
    let begin = Instant::now();
    for i in 0..seconds * fps {
        let until = Duration::from_nanos(i * 1_000_000_000 / fps);
        std::thread::sleep(until.saturating_sub(begin.elapsed()));
        if i == fps / 2 && scheme != "none" {
            session.broadcast(Some(target.clone()))?;
        }
        if flag("early") && i == (seconds - 1) * fps {
            session.broadcast(None)?;
            ensure!(session.broadcast_status().is_none(), "Still connected");
        }
        while ticks(session.position(), RATE) < ticks(i + 1, v.fps) {
            for (n, signal) in signals.iter_mut().enumerate() {
                pattern::pulse(session.position(), n as u32, signal);
            }
            session.audio(&signals.each_ref().map(Some))?;
        }
        pattern::nv12(v, i, &mut frame);
        let sample = session.pipeline.upload(&frame)?;
        session
            .frame(i, &sample)
            .with_context(|| format!("Frame {i}"))?;
        if (i + 1) % fps == 0 {
            println!(
                "{}",
                serde_json::json!({"frames":i+1,"ms":begin.elapsed().as_millis(),"live":session.broadcast_status()})
            );
        }
    }
    session.finish()?;
    Ok(())
}
