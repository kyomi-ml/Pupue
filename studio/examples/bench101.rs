//! A private, off-screen producer. No display, sound, game or network access.
//! The Python driver gives each adapter/profile its own process and deadline.
use anyhow::{ensure, Context, Result};
use clap::Parser;
use serde_json::{json, Value};
use silune_studio::{
    audio::Mixer,
    gpu::{adapters, Card},
    mf::MediaRuntime,
    mux::Movie,
    session::{Hardware, Pipeline, Session},
    video::{Acceleration, Video},
};
use std::{
    io::{self, Read},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

const W: usize = 1920;
const H: usize = 1080;
const AREA: usize = W * H;

#[derive(Parser)]
enum Task {
    Cards,
    Run {
        card: String,
        #[arg(value_enum)]
        encoder: Acceleration,
        fps: u32,
        kbps: u32,
        seconds: u32,
        output: PathBuf,
    },
    /// Full-size decoded luma from FFmpeg, gray or gray10le.
    Score {
        fps: u32,
        seconds: u32,
        #[arg(long)]
        ten_bit: bool,
    },
}

// A repeatable horizontal pan with gradients, grit, fine edges, parallax
// and a separate binary clock. Render directly into reusable NV12/P010 memory.
struct Scene {
    tile: Vec<u8>,
    pixels: Vec<u8>,
}

impl Scene {
    fn new() -> Self {
        let mut tile = vec![0; AREA];
        for (i, pixel) in tile.iter_mut().enumerate() {
            let (x, y) = (i % W, i / W);
            let noise = ((i as u32).wrapping_mul(2654435761) >> 28) as usize;
            *pixel = if x % 97 < 2 || y % 73 < 2 {
                230
            } else {
                (20 + y * 96 / H + (x % 128) / 3 + 48 * (((x / 12) ^ (y / 12)) & 1) + noise) as u8
            };
        }
        Self {
            tile,
            pixels: vec![128; AREA * 3],
        }
    }

    fn draw(&mut self, frame: u32, fps: u32, ten_bit: bool) -> &[u8] {
        for (y, line) in self.pixels[..AREA].chunks_exact_mut(W).enumerate() {
            let offset = (frame as usize * (300 + y / 120 * 180) / fps as usize) % W;
            let src = &self.tile[y * W..(y + 1) * W];
            line[..W - offset].copy_from_slice(&src[offset..]);
            line[W - offset..].copy_from_slice(&src[..offset]);
            if y < 32 {
                for (bit, cell) in line[..512].chunks_exact_mut(32).enumerate() {
                    cell.fill(if frame & (1 << bit) != 0 { 235 } else { 16 });
                }
            }
        }
        let n = AREA * 3 / 2;
        if ten_bit {
            self.pixels[AREA..n].fill(128);
            for i in (0..n).rev() {
                self.pixels[i * 2 + 1] = self.pixels[i];
                self.pixels[i * 2] = 0;
            }
            &self.pixels[..n * 2]
        } else {
            &self.pixels[..n]
        }
    }
}

fn score(mut reader: impl Read, fps: u32, count: u32, ten_bit: bool) -> Result<Value> {
    let mut scene = Scene::new();
    let mut decoded = vec![0; AREA * if ten_bit { 2 } else { 1 }];
    let max = if ten_bit { 1023. } else { 255. };
    let mut squared = 0u64;
    let mut ssim = 0.;
    for frame in 0..count {
        reader
            .read_exact(&mut decoded)
            .context("Short decoded movie")?;
        let src = scene.draw(frame, fps, false);
        let luma = |i: usize| {
            if ten_bit {
                u32::from(u16::from_le_bytes([decoded[2 * i], decoded[2 * i + 1]]))
            } else {
                u32::from(decoded[i])
            }
        };
        for bit in 0..16 {
            let bright = luma(16 * W + bit * 32 + 16) as f64 > max / 2.;
            ensure!(
                bright == (frame & (1 << bit) != 0),
                "Decoded frame order differs at {frame}"
            );
        }
        // Non-overlapping 8x8 windows, population moments. SSIM constants
        // follow the full digital range of each native sample depth.
        for row in (0..H).step_by(8) {
            for col in (0..W).step_by(8) {
                let (mut x, mut y, mut xx, mut yy, mut xy) = (0u32, 0u32, 0u32, 0u32, 0u32);
                for dy in 0..8 {
                    let start = (row + dy) * W + col;
                    for (k, &v) in src[start..start + 8].iter().enumerate() {
                        let a = u32::from(v) * if ten_bit { 4 } else { 1 };
                        let b = luma(start + k);
                        ensure!(b <= 1023, "Out of range luma");
                        x += a;
                        y += b;
                        xx += a * a;
                        yy += b * b;
                        xy += a * b;
                    }
                }
                squared += u64::from(xx + yy - 2 * xy);
                let [x, y, xx, yy, xy] = [x, y, xx, yy, xy].map(|v| f64::from(v) / 64.);
                let c1 = (0.01 * max).powi(2);
                let c2 = (0.03 * max).powi(2);
                ssim += (2. * x * y + c1) * (2. * (xy - x * y) + c2)
                    / ((x * x + y * y + c1) * (xx - x * x + yy - y * y + c2));
            }
        }
    }
    ensure!(reader.read(&mut [0])? == 0, "Extra decoded frames");
    let samples = f64::from(count) * AREA as f64;
    Ok(json!({
        "decoded":count,
        "lossless_y":squared==0,
        "psnr_y_db":(squared!=0).then(||10.*(samples*max*max/squared as f64).log10()),
        "ssim_y":ssim*64./samples,
    }))
}

fn pacing(mut times: Vec<f64>) -> Value {
    let count = times.len();
    times.sort_by(|x, y| y.total_cmp(x));
    let slow = count.div_ceil(100);
    json!({
        "frames":count, "fps":count as f64/times.iter().sum::<f64>(),
        "low_1":slow as f64/times[..slow].iter().sum::<f64>(),
        "longest_ms":times[0]*1000.,
    })
}

fn paced(
    v: Video,
    count: u32,
    scene: &mut Scene,
    mut render: impl FnMut(u32, &[u8]) -> Result<()>,
) -> Result<Value> {
    let mut periods = Vec::with_capacity(count as usize);
    let step = Duration::from_secs_f64(1. / f64::from(v.fps));
    let mut previous = Instant::now();
    let mut next = previous + step;
    for i in 0..count {
        render(i, scene.draw(i, v.fps, v.encoder.hdr()))?;
        if let Some(wait) = next.checked_duration_since(Instant::now()) {
            std::thread::sleep(wait);
        }
        let now = Instant::now();
        periods.push((now - previous).as_secs_f64());
        previous = now;
        // No burst of catch-up submissions after a missed slot.
        next = if now >= next + step {
            now + step
        } else {
            next + step
        };
    }
    Ok(pacing(periods))
}

fn submit(
    hw: &Hardware,
    pixels: &[u8],
) -> Result<windows::Win32::Media::MediaFoundation::IMFSample> {
    let sample = hw.pool.upload(&hw.device, pixels)?;
    // SAFETY: this thread owns the immediate context. Both phases submit
    // their off-screen uploads even when no encoder consumes the surface.
    unsafe { hw.device.context.Flush() };
    Ok(sample)
}

fn run(card: Card, v: Video, seconds: u32, path: &Path) -> Result<Value> {
    let mut scene = Scene::new();
    let count = v.fps * seconds;
    let setup = Instant::now();
    let pipe = Pipeline::selected(v, None, Some(card))?;
    let startup_ms = setup.elapsed().as_millis();
    let hw = pipe.hardware().context("Hardware required")?;
    ensure!(hw.device.adapter.card == card, "Adapter substitution");
    let description = pipe.description();
    for i in 0..8 {
        submit(hw, scene.draw(i, v.fps, v.encoder.hdr()))?;
    }
    let baseline = paced(v, count, &mut scene, |_, pixels| {
        submit(hw, pixels)?;
        Ok(())
    })?;
    let mut session = Session::new(pipe, Mixer::new(vec![], false)?, Movie::create(path)?)?;
    let load = paced(v, count, &mut scene, |i, pixels| {
        let sample = submit(
            session.pipeline.hardware().context("Hardware required")?,
            pixels,
        )?;
        session.frame(u64::from(i), &sample)
    })?;
    let drain = Instant::now();
    ensure!(
        session.finish()?.frames() == u64::from(count),
        "Incomplete paced recording"
    );
    let drain_ms = drain.elapsed().as_millis();
    // Use a separate movie for uncapped throughput, including drain and file
    // publication. Both sessions go through Silune's normal adapter checks.
    let pipe = Pipeline::selected(v, None, Some(card))?;
    ensure!(
        pipe.hardware()
            .is_some_and(|hw| hw.device.adapter.card == card)
            && pipe.description() == description,
        "Profile changed"
    );
    let scratch = tempfile::tempdir()?;
    let movie = Movie::create(&scratch.path().join("burst.mp4"))?;
    let mut burst = Session::new(pipe, Mixer::new(vec![], false)?, movie)?;
    let start = Instant::now();
    for i in 0..count {
        let sample = burst
            .pipeline
            .upload(scene.draw(i, v.fps, v.encoder.hdr()))?;
        burst.frame(u64::from(i), &sample)?;
    }
    ensure!(
        burst.finish()?.frames() == u64::from(count),
        "Incomplete burst recording"
    );
    let burst_fps = f64::from(count) / start.elapsed().as_secs_f64();
    Ok(
        json!({"encoder":description,"startup_ms":startup_ms,"baseline":baseline,"recording":load,
        "drain_ms":drain_ms,"burst_fps":burst_fps,"bytes":path.metadata()?.len()}),
    )
}

fn main() -> Result<()> {
    let duration = |fps: u32, seconds: u32| -> Result<()> {
        ensure!(
            matches!(fps, 60 | 120 | 144) && (1..=10).contains(&seconds),
            "Expected 60/120/144 fps and 1–10 seconds"
        );
        Ok(())
    };
    let report = match Task::parse() {
        Task::Cards => {
            let _runtime = MediaRuntime::start()?;
            Value::Array(
                adapters()?
                    .into_iter()
                    .map(|gpu| {
                        json!({
                            "name":gpu.name,"card":gpu.card,"vendor":gpu.card.brand()
                        })
                    })
                    .collect(),
            )
        }
        Task::Run {
            card,
            encoder,
            fps,
            kbps,
            seconds,
            output,
        } => {
            duration(fps, seconds)?;
            ensure!(encoder != Acceleration::Software, "Explicit hardware only");
            let _runtime = MediaRuntime::start()?;
            let video = Video {
                width: W as u32,
                height: H as u32,
                encoder,
                fps,
                kbps,
            }
            .validate()?;
            run(serde_json::from_str(&card)?, video, seconds, &output)?
        }
        Task::Score {
            fps,
            seconds,
            ten_bit,
        } => {
            duration(fps, seconds)?;
            score(io::stdin().lock(), fps, fps * seconds, ten_bit)?
        }
    };
    println!("{report}");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn identical_luma_and_short_decode() -> Result<()> {
        let mut scene = Scene::new();
        let y = &scene.draw(0, 60, false)[..AREA];
        let result = score(y, 60, 1, false)?;
        assert_eq!(result["lossless_y"], true);
        assert_eq!(result["ssim_y"], 1.);
        assert!(score(y, 60, 2, false).is_err());
        let ten: Vec<_> = y
            .iter()
            .flat_map(|&p| (u16::from(p) * 4).to_le_bytes())
            .collect();
        assert_eq!(score(&ten[..], 60, 1, true)?["ssim_y"], 1.);
        Ok(())
    }
    #[test]
    fn one_percent_low_uses_slowest_frame_times() {
        let mut samples = vec![0.01; 200];
        samples[0] = 0.03;
        samples[1] = 0.05;
        assert_eq!(pacing(samples)["low_1"], 25.);
    }

    #[test]
    fn quality_check_rejects_repeated_out_of_order_or_extra_frames() {
        let mut scene = Scene::new();
        let y = &scene.draw(0, 60, false)[..AREA];
        assert!(score(y.chain(y), 60, 2, false).is_err());
        assert!(score(y.chain(y), 60, 1, false).is_err());
        let y = &scene.draw(1, 60, false)[..AREA];
        assert!(score(y, 60, 1, false).is_err());
    }
}
