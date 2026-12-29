//! Media Foundation test with isolated synthetic signals and no audio devices.
use anyhow::{ensure, Context, Result};
use silune_studio::{
    audio::{Mixer, Strip, BLOCK},
    mf::MediaRuntime,
    pattern,
    replay::Outputs,
    session::{Pipeline, Session},
    shortcut::Chord,
    video::{ticks, Acceleration, Video, RATE},
};
use std::path::PathBuf;

fn tone(hz: u32, at: u64) -> f32 {
    let fraction = ((at * u64::from(hz)) % u64::from(RATE)) as f32 / RATE as f32;
    0.125 * (fraction * std::f32::consts::TAU).sin()
}
fn main() -> Result<()> {
    let _mf = MediaRuntime::start()?;
    let path = PathBuf::from(std::env::args_os().nth(1).context("Output MP4")?);
    let v = Video {
        width: 640,
        height: 360,
        kbps: 3000,
        fps: 30,
        encoder: Acceleration::Software,
    };
    let voice = Strip {
        routes: Some(2),
        ..Strip::new("Voice")
    };
    let mic = Strip {
        delay_ms: 250,
        mono: true,
        ptt: Some(Chord(118, 0)),
        ..Strip::new("Mic")
    };
    let mut fx = Strip {
        routes: Some(1 | 16 | 32),
        volume: 0.5,
        ..Strip::new("FX")
    };
    let mixer = Mixer::new(vec![Strip::new("Game"), voice, mic, fx.clone()], true)?;
    ensure!(mixer.tracks() == ["Mix", "Voice", "Game", "Mic", "FX", "FX"]);
    let out = Outputs::open(&path, v, mixer.tracks().len(), None)?;
    let mut s = Session::new(Pipeline::create(v, None)?, mixer, out)?;
    let mut frame = vec![0; v.nv12_size()];
    let mut signals = [[0.; BLOCK]; 4];
    let rate = u64::from(RATE);
    for i in 0..6 * u64::from(v.fps) {
        while ticks(s.position(), RATE) < ticks(i + 1, v.fps) {
            let at = s.position();
            if !fx.mute && at >= 2 * rate {
                fx.mute = true;
                s.mixer.update(3, fx.clone())?;
            }
            s.mixer.gates(at, |_| (rate..3 * rate).contains(&at));
            for j in (0..BLOCK).step_by(2) {
                let t = at + (j / 2) as u64;
                signals[0][j] = tone(400, t);
                signals[0][j + 1] = tone(500, t);
                signals[1][j..j + 2].fill(tone(600, t));
                signals[2][j] = tone(800, t);
                signals[2][j + 1] = 0.;
                signals[3][j..j + 2].fill(tone(1000, t));
            }
            s.audio(&signals.each_ref().map(Some))?;
        }
        pattern::nv12(v, i, &mut frame);
        let sample = s.pipeline.upload(&frame)?;
        s.frame(i, &sample)?;
    }
    let finished = s.finish()?;
    ensure!(finished.warning.is_none() && path.is_file());
    Ok(())
}
