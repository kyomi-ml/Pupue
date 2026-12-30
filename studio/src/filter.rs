//! Independent, declarative colour filter importer. Only the JSON bytes cross
//! the child boundary. The compositor gets a fixed 17³ table, never code.
use crate::companion::Companion;
use anyhow::{ensure, Context, Result};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::{Deserialize, Serialize};
use std::io::{Read, Write};
use std::path::Path;
use std::time::Duration;

pub const ARG: &str = "--studio-filter-v1";
pub(crate) const SIDE: usize = 17;
const BYTES: usize = SIDE * SIDE * SIDE * 4;
const MAX_INPUT: usize = 32 * 1024;
const MAX_RESPONSE: usize = 32 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Grade {
    pub name: String,
    pub(crate) pixels: String,
}

fn name_ok(name: &str) -> bool {
    !name.trim().is_empty() && name.chars().count() <= 64 && !name.chars().any(char::is_control)
}
impl Grade {
    pub(crate) fn decode(&self) -> Result<Vec<u8>> {
        ensure!(
            name_ok(&self.name)
                && self.pixels.len() == base64::encoded_len(BYTES, true).unwrap_or_default(),
            "Invalid filter"
        );
        let bytes = STANDARD.decode(&self.pixels)?;
        ensure!(
            bytes.len() == BYTES && bytes.iter().skip(3).step_by(4).all(|a| *a == 255),
            "Invalid filter data"
        );
        Ok(bytes)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Recipe {
    version: u32,
    name: String,
    operations: Vec<Op>,
}
#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum Op {
    Exposure {
        stops: f32,
    },
    Gamma {
        rgb: [f32; 3],
    },
    Matrix {
        rows: [[f32; 4]; 3],
    },
    Saturation {
        factor: f32,
    },
    Duotone {
        shadows: [f32; 3],
        lights: [f32; 3],
        mix: f32,
    },
    Curve {
        values: [f32; 5],
    },
}
fn luma([r, g, b]: [f32; 3]) -> f32 {
    r * 0.2126 + g * 0.7152 + b * 0.0722
}
impl Op {
    fn valid(&self) -> bool {
        match self {
            Self::Exposure { stops } => (-5.0..=5.).contains(stops),
            Self::Gamma { rgb } => rgb.iter().all(|v| (0.1..=8.).contains(v)),
            Self::Matrix { rows } => rows.iter().flatten().all(|v| (-4.0..=4.0).contains(v)),
            Self::Saturation { factor } => (0.0..=4.).contains(factor),
            Self::Duotone {
                shadows,
                lights,
                mix,
            } => shadows
                .iter()
                .chain(lights)
                .chain([mix])
                .all(|v| (0.0..=1.).contains(v)),
            Self::Curve { values } => values.iter().all(|v| (0.0..=1.).contains(v)),
        }
    }
    fn map(&self, input: [f32; 3]) -> [f32; 3] {
        let output = match self {
            Self::Exposure { stops } => input.map(|v| v * stops.exp2()),
            Self::Gamma { rgb } => std::array::from_fn(|i| input[i].powf(1. / rgb[i])),
            Self::Matrix { rows } => {
                rows.map(|[x, y, z, b]| x * input[0] + y * input[1] + z * input[2] + b)
            }
            Self::Saturation { factor } => input.map(|x| luma(input) + (x - luma(input)) * factor),
            Self::Duotone {
                shadows,
                lights,
                mix,
            } => std::array::from_fn(|i| {
                let color = shadows[i] + (lights[i] - shadows[i]) * luma(input);
                input[i] + (color - input[i]) * mix
            }),
            Self::Curve { values } => input.map(|x| {
                let t = x * 4.;
                let i = (t as usize).min(3);
                values[i] + (values[i + 1] - values[i]) * (t - i as f32)
            }),
        };
        output.map(|v| v.clamp(0., 1.))
    }
}
pub(crate) fn compile(input: &[u8]) -> Result<Grade> {
    ensure!(input.len() <= MAX_INPUT, "Oversized filter");
    let recipe: Recipe =
        serde_json::from_slice(input).map_err(|_| anyhow::anyhow!("Invalid filter format"))?;
    ensure!(
        recipe.version == 1
            && name_ok(&recipe.name)
            && (1..=16).contains(&recipe.operations.len())
            && recipe.operations.iter().all(Op::valid),
        "Invalid filter operations"
    );
    let mut bytes = Vec::with_capacity(BYTES);
    // Atlas layout matches the existing 3D LUT shader (BGRA, red fastest).
    for g in 0..SIDE {
        for b in 0..SIDE {
            for r in 0..SIDE {
                let base = [r, g, b].map(|c| c as f32 / (SIDE - 1) as f32);
                let [r, g, b] = recipe
                    .operations
                    .iter()
                    .fold(base, |x, op| op.map(x))
                    .map(|x| (255. * x).round() as u8);
                bytes.extend_from_slice(&[b, g, r, 255]);
            }
        }
    }
    Ok(Grade {
        name: recipe.name,
        pixels: STANDARD.encode(bytes),
    })
}

pub fn serve() -> Result<()> {
    let mut input = Vec::new();
    std::io::stdin()
        .lock()
        .take((MAX_INPUT + 1) as u64)
        .read_to_end(&mut input)?;
    let grade = compile(&input)?;
    let mut out = std::io::stdout().lock();
    serde_json::to_writer(&mut out, &grade)?;
    out.flush()?;
    Ok(())
}

pub(crate) fn import(path: &Path) -> Result<Grade> {
    ensure!(
        crate::scenes::local_file(path)? == "json",
        "Choose a JSON filter"
    );
    let mut input = Vec::new();
    crate::library::scene_file(path)?
        .take((MAX_INPUT + 1) as u64)
        .read_to_end(&mut input)?;
    ensure!(
        !input.is_empty() && input.len() <= MAX_INPUT,
        "Choose a JSON filter up to 32 KiB"
    );
    let pipes = Companion::spawn(ARG)?;
    exchange(pipes, input, Duration::from_secs(4))
}
type Pipes = (
    Companion,
    std::process::ChildStdin,
    std::process::ChildStdout,
);
fn exchange(
    (child, mut writer, reader): Pipes,
    input: Vec<u8>,
    timeout: Duration,
) -> Result<Grade> {
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    let work = std::thread::Builder::new()
        .name("silune-filter-pipe".into())
        .spawn(move || {
            let result = (|| -> Result<Grade> {
                writer.write_all(&input)?;
                drop(writer);
                let mut answer = Vec::new();
                reader
                    .take((MAX_RESPONSE + 1) as u64)
                    .read_to_end(&mut answer)?;
                ensure!(
                    answer.len() <= MAX_RESPONSE,
                    "Filter response limit exceeded"
                );
                let grade: Grade = serde_json::from_slice(&answer)
                    .context("Unsupported filter or worker stopped")?;
                grade.decode()?;
                Ok(grade)
            })();
            let _ = tx.send(result);
        })?;
    let result = rx.recv_timeout(timeout);
    // Dropping the owner terminates the child even if it is stuck on a pipe.
    drop(child);
    let _ = work.join();
    result.context("Filter timed out")?
}

#[cfg(test)]
pub(crate) fn check_crash(exe: &Path) -> Result<()> {
    let mut pipes = Companion::at(exe, ARG)?;
    // Kill only our test child while it is blocked waiting for the recipe.
    pipes.0.terminate_test_worker()?;
    ensure!(exchange(pipes, b"{}".to_vec(), Duration::from_secs(2)).is_err());
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    const TINT: &[u8] = br#"{"version":1,"name":"Tint","operations":[
        {"kind":"exposure","stops":0},{"kind":"gamma","rgb":[1,1,1]},
        {"kind":"saturation","factor":1},{"kind":"curve","values":[0,0.25,0.5,0.75,1]},
        {"kind":"duotone","shadows":[1,0,0],"lights":[0,0,1],"mix":1}
    ]}"#;
    #[test]
    fn declarative_filters_accept_only_bounded_numeric_transforms() -> Result<()> {
        let mut grade = compile(TINT)?;
        let data = grade.decode()?;
        assert_eq!(&data[0..4], [0, 0, 255, 255]);
        assert_eq!(&data[BYTES - 4..], [255, 0, 0, 255]);
        grade.pixels.pop();
        assert!(grade.decode().is_err());
        let src = std::str::from_utf8(TINT)?;
        for (old, new) in [
            ("exposure", "script"),
            ("stops", "file"),
            ("\"factor\":1", "\"factor\":7"),
            ("[1,1,1]", "[0,1,1]"),
            ("version\":1", "version\":2"),
        ] {
            assert!(compile(src.replace(old, new).as_bytes()).is_err());
        }
        assert!(compile(&vec![0; MAX_INPUT + 1]).is_err());
        Ok(())
    }
    #[test]
    #[ignore = "Uses a separate Rust worker in a Windows job"]
    fn filter_worker_honors_limits_and_can_restart_after_crash() -> Result<()> {
        let exe = std::path::PathBuf::from(
            std::env::var_os("SILUNE_STAGE_FIXTURE").context("Select a media worker")?,
        );
        ensure!(exe.is_absolute() && exe.is_file());
        check_crash(&exe)?;
        let run = |data: &[u8], time| exchange(Companion::at(&exe, ARG)?, data.to_vec(), time);
        let limit = Duration::from_secs(4);
        assert!(run(br#"{"dll":"unavailable.dll"}"#, limit).is_err());
        assert!(run(TINT, Duration::ZERO).is_err());
        assert_eq!(run(TINT, limit)?, compile(TINT)?);
        Ok(())
    }
}
