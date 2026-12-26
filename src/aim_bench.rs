//! Headless aim benchmark: captures the configured aim FOV and runs the real
//! HSV detector on it without touching the board or sending any motion.
//! Useful for tuning `aim_capture_fov_*` / `aim_max_fps` and for checking that
//! the detector finds the intended colour before launching a game.

use std::time::{Duration, Instant};

use serde_json::Value;

use crate::aim_runtime::AimRuntime;
use crate::config::Config;

fn percentile(sorted: &[f64], p: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let rank = ((p / 100.0) * sorted.len() as f64).ceil() as usize;
    sorted[rank.saturating_sub(1).min(sorted.len() - 1)]
}

fn bench_config(cfg: &Config) -> Config {
    let mut bench = cfg.clone();
    // AimRuntime only captures while aim is active. Force the local copy on;
    // never mutate the user's sealed profile or send a command.
    bench.set("aim_enabled", Value::Bool(true));
    bench.set("aim_recoil_enabled", Value::Bool(false));
    bench.set("aim_hold_keys", Value::String("off".to_string()));
    bench.set("aim_toggle_key", Value::String("off".to_string()));
    bench
}

/// Run the benchmark for `seconds` (clamped to 0.5..=30). Returns a process
/// exit code: 0 if frames were captured, 1 otherwise.
pub fn run(cfg: &Config, seconds: Option<f64>, json: bool) -> i32 {
    let duration = seconds.unwrap_or(3.0).clamp(0.5, 30.0);
    let bench = bench_config(cfg);
    let mut aim = match AimRuntime::new(&bench) {
        Ok(aim) => aim,
        Err(error) => {
            eprintln!("Aim bench: cannot open capture: {error}");
            return 1;
        }
    };
    let settings = *aim.settings();
    let started = Instant::now();
    let mut samples_ms: Vec<f64> = Vec::new();
    let mut last_error: Option<String> = None;
    while started.elapsed().as_secs_f64() < duration {
        let now = started.elapsed().as_secs_f64();
        let tick_started = Instant::now();
        let tick = aim.tick(&bench, None, now);
        if tick.captured {
            samples_ms.push(tick_started.elapsed().as_secs_f64() * 1000.0);
        }
        if let Some(error) = tick.error {
            if last_error.as_deref() != Some(error.as_str()) {
                eprintln!("Aim bench: {error}");
                last_error = Some(error);
            }
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    let elapsed = started.elapsed().as_secs_f64();
    samples_ms.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let frames = aim.frames;
    let targets = aim.targets;
    let moves_sent = aim.moves_sent;
    if json {
        let report = serde_json::json!({
            "duration_s": elapsed,
            "capture_fov_x": settings.capture_fov_x,
            "capture_fov_y": settings.capture_fov_y,
            "aim_max_fps": settings.max_loops_per_sec,
            "frames": frames,
            "frames_per_s": if elapsed > 0.0 { frames as f64 / elapsed } else { 0.0 },
            "targets": targets,
            "moves_sent_offline": moves_sent,
            "frame_ms": {
                "samples": samples_ms.len(),
                "p50": percentile(&samples_ms, 50.0),
                "p95": percentile(&samples_ms, 95.0),
                "p99": percentile(&samples_ms, 99.0),
                "max": samples_ms.last().copied().unwrap_or(0.0),
            },
            "last_error": last_error,
        });
        println!("PUPUE_AIM_BENCH {}", report);
    } else {
        println!(
            "Aim bench: {}x{} FOV, limit {} fps, {:.2}s",
            settings.capture_fov_x, settings.capture_fov_y, settings.max_loops_per_sec, elapsed
        );
        println!(
            "frames={} ({:.1}/s) targets={} moves_offline={} frame_ms p50={:.3} p95={:.3} p99={:.3} max={:.3}",
            frames,
            if elapsed > 0.0 { frames as f64 / elapsed } else { 0.0 },
            targets,
            moves_sent,
            percentile(&samples_ms, 50.0),
            percentile(&samples_ms, 95.0),
            percentile(&samples_ms, 99.0),
            samples_ms.last().copied().unwrap_or(0.0)
        );
        if frames == 0 {
            println!("Aim bench: no frames captured (capture error or invalid geometry).");
        }
    }
    i32::from(frames == 0)
}

/// Capture one calibration frame and save a side-by-side BMP: original + FOV/
/// detected boxes on the left, raw HSV mask on the right. No controller I/O.
pub fn preview(cfg: &Config, path: &std::path::Path, json: bool) -> i32 {
    let bench = bench_config(cfg);
    let mut aim = match AimRuntime::new(&bench) {
        Ok(aim) => aim,
        Err(error) => {
            eprintln!("Aim preview: cannot open capture: {error}");
            return 1;
        }
    };
    match aim.save_preview(path) {
        Ok(info) => {
            if json {
                println!(
                    "PUPUE_AIM_PREVIEW {}",
                    serde_json::json!({
                        "path": path.display().to_string(),
                        "width": info.width,
                        "height": info.height,
                        "rects": info.rects,
                        "has_target": info.has_target,
                    })
                );
            } else {
                println!(
                    "Aim preview: {} ({}x{}, boxes={}, target={})",
                    path.display(),
                    info.width,
                    info.height,
                    info.rects,
                    if info.has_target { "yes" } else { "no" }
                );
            }
            0
        }
        Err(error) => {
            eprintln!("Aim preview failed: {error}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percentile_uses_nearest_rank_and_handles_empty() {
        assert_eq!(percentile(&[], 50.0), 0.0);
        let values = [1.0, 2.0, 3.0, 4.0, 5.0];
        assert_eq!(percentile(&values, 50.0), 3.0);
        assert_eq!(percentile(&values, 95.0), 5.0);
        assert_eq!(percentile(&values, 100.0), 5.0);
    }

    #[test]
    fn bench_config_never_changes_the_user_profile() {
        let mut data = crate::config::defaults();
        data.insert("aim_enabled".into(), Value::Bool(false));
        let original = Config::new("memory", data);
        let bench = bench_config(&original);
        assert_eq!(original.get_bool("aim_enabled"), Some(false));
        assert_eq!(bench.get_bool("aim_enabled"), Some(true));
        assert_eq!(bench.get_str("aim_hold_keys"), Some("off"));
        assert_eq!(bench.get_str("aim_toggle_key"), Some("off"));
    }
}
