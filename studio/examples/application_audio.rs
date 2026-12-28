//! Only our own process is targeted. The fixture never renders any audio
//! and must receive silence even when a different app is playing sound.
use anyhow::{ensure, Result};
use silune_studio::{
    mf::MediaRuntime,
    wasapi::{timestamp, Endpoint, Inputs, Source},
};
use std::time::{Duration, Instant};

fn main() -> Result<()> {
    let _runtime = MediaRuntime::start()?;
    let source = Source::new(
        "Silent fixture",
        Endpoint::Application {
            pid: std::process::id(),
        },
    );
    for _ in 0..2 {
        let mut inputs = Inputs::open(std::slice::from_ref(&source))?;
        inputs.start(timestamp()?, 0)?;
        let clock = Instant::now();
        let mut peak = 0.0f32;
        for i in 1..=48 {
            std::thread::sleep(
                Duration::from_secs_f64(i as f64 * 1024. / 48000.).saturating_sub(clock.elapsed()),
            );
            inputs.poll(timestamp()?);
            ensure!(inputs.lost().is_empty(), "Endpoint disappeared");
            let signals = inputs.take();
            let block = signals[0].ok_or_else(|| anyhow::anyhow!("No audio source"))?;
            peak = block.iter().fold(peak, |x, y| x.max(y.abs()));
        }
        inputs.pause()?;
        println!(
            "Application loopback, silent process: {} packets, 49152 frames, peak {} PCM units",
            inputs.packets(0),
            peak * 32768.
        );
        ensure!(
            inputs.packets(0) > 0 && peak == 0.0,
            "No WASAPI data or audio leaked"
        );
        inputs.start(timestamp()?, 0)?;
        inputs.pause()?;
    }
    Ok(())
}
