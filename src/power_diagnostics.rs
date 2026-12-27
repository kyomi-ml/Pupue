//! Correlate independently measured 5 V samples with passive board status.
//!
//! Rust port of core/power_diagnostics.py: bounded CSV readers, health coverage
//! analysis, offline power comparison and the passive board-health recorder.

use std::collections::VecDeque;
use std::fs;
use std::io::Write;
use std::path::Path;
use std::time::{Duration, Instant};

use serde_json::{json, Map, Value};

/// Required header of the external voltage trace CSV.
pub const VOLTAGE_COLUMNS: [&str; 2] = ["seconds", "volts"];
/// Required header of the passive board-health CSV.
pub const HEALTH_COLUMNS: [&str; 3] = ["seconds", "usb_disconnects", "mouse_disconnects"];
/// Maximum accepted CSV size in bytes.
pub const MAX_CSV_BYTES: u64 = 8 * 1024 * 1024;
/// Maximum accepted data rows per CSV.
pub const MAX_CSV_ROWS: usize = 150_000;
/// Board health sampling period in seconds.
pub const PERIOD_S: f64 = 0.25;
/// Largest tolerated gap between health samples.
pub const MAX_HEALTH_GAP_S: f64 = 3.0 * PERIOD_S;
/// Minimum covered fraction for a complete health recording.
pub const MIN_COVERAGE: f64 = 0.90;
const EPSILON: f64 = 1e-9;

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|value| value.to_string_lossy().to_string())
        .unwrap_or_else(|| path.display().to_string())
}

fn parse_csv_line(line: &str) -> Vec<String> {
    let mut fields: Vec<String> = Vec::new();
    let mut current = String::new();
    let mut chars = line.chars().peekable();
    let mut quoted = false;
    while let Some(character) = chars.next() {
        if quoted {
            if character == '"' {
                if chars.peek() == Some(&'"') {
                    current.push('"');
                    chars.next();
                } else {
                    quoted = false;
                }
            } else {
                current.push(character);
            }
        } else {
            match character {
                '"' if current.is_empty() => quoted = true,
                '"' => current.push('"'),
                ',' => {
                    fields.push(std::mem::take(&mut current));
                }
                other => current.push(other),
            }
        }
    }
    fields.push(current);
    fields
}

fn read_csv<T, F>(path: &Path, columns: &[&str], parse: F) -> Result<Vec<(f64, T)>, String>
where
    F: Fn(&[String]) -> Result<T, String>,
{
    let name = file_name(path);
    let size = fs::metadata(path).map_err(|error| error.to_string())?.len();
    if size > MAX_CSV_BYTES {
        return Err(format!("{} exceeds 8 MiB", name));
    }
    let bytes = fs::read(path).map_err(|error| error.to_string())?;
    let content = String::from_utf8(bytes).map_err(|error| format!("{}: {}", name, error))?;
    let content = content.strip_prefix('\u{feff}').unwrap_or(&content);
    let mut lines = content.split('\n');
    let first = lines.next().unwrap_or("");
    let header_line = first.strip_suffix('\r').unwrap_or(first);
    let header = parse_csv_line(header_line);
    if header
        .iter()
        .map(String::as_str)
        .ne(columns.iter().copied())
    {
        // A single empty line is how csv.reader represents an empty record.
        if !(header_line.is_empty() && columns.is_empty()) {
            return Err(format!("{} must start with {}", name, columns.join(",")));
        }
    }
    let mut rows: Vec<(f64, T)> = Vec::new();
    for (offset, raw_line) in lines.enumerate() {
        let line_number = offset + 2;
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        if line.is_empty() {
            continue;
        }
        let fields = parse_csv_line(line);
        if fields.len() != columns.len() || rows.len() >= MAX_CSV_ROWS {
            return Err(format!(
                "{} has an unexpected row shape or count at line {}",
                name, line_number
            ));
        }
        let seconds: f64 = fields[0]
            .trim()
            .parse()
            .map_err(|_| format!("{}, line {}: invalid seconds value", name, line_number))?;
        let values = parse(&fields[1..])
            .map_err(|error| format!("{}, line {}: {}", name, line_number, error))?;
        if !seconds.is_finite()
            || seconds < 0.0
            || rows
                .last()
                .is_some_and(|(previous, _)| seconds <= *previous)
        {
            return Err(format!(
                "{}, line {}: time must be finite, nonnegative and strictly increasing",
                name, line_number
            ));
        }
        rows.push((seconds, values));
    }
    if rows.len() < 2 {
        return Err(format!("{} needs at least two valid sample rows", name));
    }
    Ok(rows)
}

fn parse_volts(values: &[String]) -> Result<f64, String> {
    let volts: f64 = values[0]
        .trim()
        .parse()
        .map_err(|_| "invalid voltage value".to_string())?;
    if !volts.is_finite() || !(0.0..=30.0).contains(&volts) {
        return Err("expected a finite value between 0 and 30 V".to_string());
    }
    Ok(volts)
}

fn parse_counters(values: &[String]) -> Result<(i64, i64), String> {
    let mut counters = [0i64; 2];
    for (index, raw) in values.iter().enumerate() {
        let number: i64 = raw
            .trim()
            .parse()
            .map_err(|_| "expected unsigned 16-bit counters".to_string())?;
        if !(0..=65535).contains(&number) {
            return Err("expected unsigned 16-bit counters".to_string());
        }
        counters[index] = number;
    }
    Ok((counters[0], counters[1]))
}

fn round_to(value: f64, places: i32) -> f64 {
    let scale = 10f64.powi(places);
    (value * scale).round() / scale
}

fn coverage(rows: &[(f64, i64, i64)], start_s: f64, stop_s: f64) -> Value {
    let mut previous = start_s;
    let mut largest = 0.0f64;
    let mut covered = 0.0f64;
    for (index, (when, _, _)) in rows.iter().enumerate() {
        let gap = when - previous;
        if index > 0 {
            covered += gap.min(PERIOD_S);
        }
        largest = largest.max(gap);
        previous = *when;
    }
    let tail = stop_s - previous;
    largest = largest.max(tail);
    if !rows.is_empty() {
        covered += tail.min(PERIOD_S);
    }
    let fraction = covered / (stop_s - start_s);
    let complete = rows.len() >= 2
        && largest <= MAX_HEALTH_GAP_S + EPSILON
        && fraction + EPSILON >= MIN_COVERAGE;
    json!({
        "complete": complete,
        "coverage_pct": round_to(100.0 * fraction, 2),
        "max_gap_s": round_to(largest, 6),
        "allowed_gap_s": MAX_HEALTH_GAP_S,
        "minimum_pct": MIN_COVERAGE * 100.0,
    })
}

/// Use logger samples near each interval in which a counter increased.
pub fn compare_power_with(
    voltage_file: &Path,
    health_file: &Path,
    limit_v: f64,
    margin_s: f64,
    max_gap_s: f64,
) -> Result<Value, String> {
    if !limit_v.is_finite()
        || !(limit_v > 0.0 && limit_v <= 30.0)
        || !margin_s.is_finite()
        || !(0.0..=30.0).contains(&margin_s)
        || !max_gap_s.is_finite()
        || !(max_gap_s > 0.0 && max_gap_s <= 30.0)
    {
        return Err("invalid voltage threshold, margin, or maximum sample gap".to_string());
    }
    let voltage: Vec<(f64, f64)> = read_csv(voltage_file, &VOLTAGE_COLUMNS, parse_volts)?;
    let health_pairs: Vec<(f64, (i64, i64))> =
        read_csv(health_file, &HEALTH_COLUMNS, parse_counters)?;
    let health: Vec<(f64, i64, i64)> = health_pairs
        .into_iter()
        .map(|(when, (usb, mouse))| (when, usb, mouse))
        .collect();
    let times: Vec<f64> = voltage.iter().map(|(when, _)| *when).collect();
    let values: Vec<f64> = voltage.iter().map(|(_, value)| *value).collect();
    if times[times.len() - 1] <= health[0].0 || health[health.len() - 1].0 <= times[0] {
        return Err(
            "the measurement streams do not overlap; verify their relative time origin".to_string(),
        );
    }
    let coverage_start = health[0].0.min(times[0]);
    let coverage_stop = health[health.len() - 1].0.max(times[times.len() - 1]);
    let health_coverage = coverage(&health, coverage_start, coverage_stop);
    let mut resets = 0i64;
    let mut events: Vec<Value> = Vec::new();
    let gap_tolerance = max_gap_s + EPSILON;
    let mut breaks: Vec<i64> = Vec::with_capacity(times.len());
    breaks.push(0);
    for index in 1..times.len() {
        let extra = if times[index] - times[index - 1] > gap_tolerance {
            1
        } else {
            0
        };
        breaks.push(breaks[index - 1] + extra);
    }
    let mut minimums: VecDeque<usize> = VecDeque::new();
    let mut first = 0usize;
    let mut end = 0usize;
    for index in 0..(health.len() - 1) {
        let (before_s, before_usb, before_mouse) = health[index];
        let (after_s, after_usb, after_mouse) = health[index + 1];
        let delta_usb = after_usb - before_usb;
        let delta_mouse = after_mouse - before_mouse;
        if delta_usb < 0 || delta_mouse < 0 {
            resets += 1;
            continue;
        }
        if delta_usb == 0 && delta_mouse == 0 {
            continue;
        }
        let start = (before_s - margin_s).max(0.0);
        let stop = after_s + margin_s;
        first += times[first..].partition_point(|when| *when < start);
        let former_end = end;
        let lower = first.max(end);
        end = lower + times[lower..].partition_point(|when| *when <= stop);
        while let Some(&front) = minimums.front() {
            if front < first {
                minimums.pop_front();
            } else {
                break;
            }
        }
        for sample in former_end.max(first)..end {
            while let Some(&back) = minimums.back() {
                if values[back] >= values[sample] {
                    minimums.pop_back();
                } else {
                    break;
                }
            }
            minimums.push_back(sample);
        }
        let minimum = minimums.front().map(|&sample| values[sample]);
        let covered = |first: usize, end: usize| -> bool {
            first < end
                && times[first] - start <= gap_tolerance
                && stop - times[end - 1] <= gap_tolerance
                && breaks[end - 1] == breaks[first]
        };
        let mut status: &'static str = if minimum.is_some_and(|value| value < limit_v) {
            "low-voltage-sample"
        } else if first < end {
            if covered(first, end) {
                "no-low-sample"
            } else {
                "insufficient-voltage-coverage"
            }
        } else {
            "insufficient-voltage-coverage"
        };
        let health_gap = after_s - before_s;
        if health_gap > MAX_HEALTH_GAP_S + EPSILON && status != "insufficient-voltage-coverage" {
            status = "insufficient-health-coverage";
        }
        let mut event = Map::new();
        event.insert("after_s".into(), json!(before_s));
        event.insert("by_s".into(), json!(after_s));
        event.insert("usb_disconnects".into(), json!(delta_usb));
        event.insert("mouse_disconnects".into(), json!(delta_mouse));
        event.insert("voltage_samples".into(), json!(end - first));
        event.insert("health_gap_s".into(), json!(round_to(health_gap, 6)));
        event.insert(
            "min_volts".into(),
            match minimum {
                Some(value) => json!(value),
                None => Value::Null,
            },
        );
        event.insert("status".into(), json!(status));
        events.push(Value::Object(event));
    }
    let minimum_value = values.iter().copied().fold(f64::INFINITY, f64::min);
    let below_limit = values.iter().filter(|value| **value < limit_v).count() as i64;
    let mut output = Map::new();
    output.insert("schema_version".into(), json!(1));
    output.insert("voltage_samples".into(), json!(voltage.len()));
    output.insert("health_samples".into(), json!(health.len()));
    output.insert("health_coverage".into(), health_coverage);
    output.insert("min_volts".into(), json!(minimum_value));
    output.insert("limit_v".into(), json!(limit_v));
    output.insert("margin_s".into(), json!(margin_s));
    output.insert("max_gap_s".into(), json!(max_gap_s));
    output.insert("counter_resets".into(), json!(resets));
    output.insert("disconnect_intervals".into(), Value::Array(events));
    output.insert("below_limit_samples".into(), json!(below_limit));
    Ok(Value::Object(output))
}

/// Compare external voltage and board health CSV files with default thresholds.
pub fn compare_power(voltage_file: &Path, health_file: &Path) -> Result<Value, String> {
    compare_power_with(voltage_file, health_file, 4.75, 0.25, 0.25)
}

// ---------------------------------------------------------------------------
// Passive board-health recording
// ---------------------------------------------------------------------------

/// The board operations needed by the passive health recorder.
///
/// Implement this for the platform HID link (or a thin adapter) and the camera
/// and input paths are never touched.
pub trait HealthLink {
    fn connect(&mut self) -> bool;
    fn handshake(&mut self) -> Value;
    fn read_stats(&mut self, timeout_ms: u32) -> Option<Value>;
    fn stats_io_error_count(&self) -> u32 {
        0
    }
    /// Optional POST read used by the hardware-lab observer.
    fn read_selftest(&mut self, timeout_ms: u32) -> Option<Value> {
        let _ = timeout_ms;
        None
    }
    /// Optional list of HID interface paths, for the hardware-lab observer.
    fn list_interfaces(&self) -> Vec<String> {
        Vec::new()
    }
    fn close(&mut self);
}

/// Optional observer used by the Hardware Lab (start / observe / finish).
pub trait HealthObserver {
    /// Called once after the handshake; an error aborts the recording.
    fn start(&mut self, identity: &Value, link: &mut dyn HealthLink) -> Result<(), String> {
        let _ = (identity, link);
        Ok(())
    }
    /// Called for every accepted sample; an error aborts the recording.
    fn observe(&mut self, elapsed: f64, status: &Value) -> Result<(), String> {
        let _ = (elapsed, status);
        Ok(())
    }
    fn finish(&mut self, link: &mut dyn HealthLink) {
        let _ = link;
    }
}

/// Monotonic clock and sleep source, injectable for deterministic tests.
pub trait HealthClock {
    fn monotonic(&self) -> f64;
    fn sleep(&mut self, seconds: f64);
}

/// Real monotonic clock relative to its creation time.
pub struct SystemClock {
    start: Instant,
}

impl SystemClock {
    pub fn new() -> Self {
        Self {
            start: Instant::now(),
        }
    }
}

impl Default for SystemClock {
    fn default() -> Self {
        Self::new()
    }
}

impl HealthClock for SystemClock {
    fn monotonic(&self) -> f64 {
        self.start.elapsed().as_secs_f64()
    }

    fn sleep(&mut self, seconds: f64) {
        if seconds > 0.0 {
            std::thread::sleep(Duration::from_secs_f64(seconds));
        }
    }
}

fn is_zero_state(value: Option<&Value>) -> bool {
    match value {
        Some(Value::Number(number)) => number.as_f64() == Some(0.0),
        _ => false,
    }
}

fn idle_status(status: Option<&Value>) -> bool {
    let Some(status) = status else {
        return false;
    };
    status.get("trigger_on") == Some(&Value::Bool(false)) && is_zero_state(status.get("state"))
}

fn status_truthy(status: &Option<Value>) -> bool {
    status
        .as_ref()
        .and_then(Value::as_object)
        .is_some_and(|map| !map.is_empty())
}

/// Record only time and cumulative disconnect counts from an idle board.
///
/// The CSV is published only after the recording passed coverage validation; a
/// failed or interrupted run never leaves a partial CSV behind. The link is
/// always closed.
pub fn record_health_with(
    output: &Path,
    duration: f64,
    link: &mut dyn HealthLink,
    observer: Option<&mut dyn HealthObserver>,
    clock: &mut dyn HealthClock,
) -> Result<usize, String> {
    if !duration.is_finite() || !(1.0..=600.0).contains(&duration) {
        return Err("health duration must be between 1 and 600 seconds".to_string());
    }
    if output.exists() {
        return Err(output.display().to_string());
    }
    let mut observer = observer;
    let result = (|| -> Result<usize, String> {
        let identity = if link.connect() {
            link.handshake()
        } else {
            json!({})
        };
        if identity.get("ok") != Some(&Value::Bool(true)) {
            return Err(
                "unable to identify the selected Leonardo running Silune firmware".to_string(),
            );
        }
        if let Some(observer) = observer.as_deref_mut() {
            observer.start(&identity, &mut *link)?;
        }
        let mut status = link.read_stats(300);
        let has_health = status_truthy(&status)
            && ["usb_disconnects", "mouse_disconnects"]
                .iter()
                .all(|key| status.as_ref().and_then(|value| value.get(*key)).is_some());
        if !has_health && (observer.is_none() || !status_truthy(&status)) {
            return Err("the board does not report USB Host health counters".to_string());
        }
        let columns: [&str; 3] = if has_health {
            ["seconds", "usb_disconnects", "mouse_disconnects"]
        } else {
            ["seconds", "reports", "dropped"]
        };
        if !idle_status(status.as_ref()) {
            return Err("board health recording requires a disarmed, idle board".to_string());
        }
        let started = clock.monotonic();
        let mut samples: Vec<(f64, i64, i64)> = Vec::new();
        let expected = (duration / PERIOD_S).ceil() as usize;
        for slot in 0..expected {
            let target = started + slot as f64 * PERIOD_S;
            let delay = target - clock.monotonic();
            if delay > 0.0 {
                clock.sleep(delay);
            }
            if slot > 0 {
                if clock.monotonic() >= (target + PERIOD_S).min(started + duration) {
                    continue;
                }
                status = link.read_stats(200);
            }
            let elapsed = clock.monotonic() - started;
            let Some(current) = status.as_ref() else {
                if link.stats_io_error_count() != 0 {
                    return Err("board health recording interrupted by a USB I/O error".to_string());
                }
                continue;
            };
            if !idle_status(Some(current)) {
                return Err(
                    "board health recording stopped because the board is armed or busy".to_string(),
                );
            }
            let mut counters = [0i64; 2];
            for (index, key) in columns[1..].iter().enumerate() {
                match current.get(*key).and_then(Value::as_i64) {
                    Some(value) if (0..=65535).contains(&value) => counters[index] = value,
                    _ => {
                        return Err("the board stopped providing valid USB Host health counters"
                            .to_string())
                    }
                }
            }
            if elapsed < duration {
                samples.push((elapsed, counters[0], counters[1]));
                if let Some(observer) = observer.as_deref_mut() {
                    observer.observe(elapsed, current)?;
                }
            }
        }
        let remaining = started + duration - clock.monotonic();
        if remaining > 0.0 {
            clock.sleep(remaining);
        }
        if let Some(observer) = observer.as_deref_mut() {
            observer.finish(&mut *link);
        }
        let measured = coverage(&samples, 0.0, duration);
        let complete = measured
            .get("complete")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if !complete || (samples.len() as f64) < expected as f64 * MIN_COVERAGE {
            let pct = measured
                .get("coverage_pct")
                .and_then(Value::as_f64)
                .unwrap_or(0.0);
            let gap = measured
                .get("max_gap_s")
                .and_then(Value::as_f64)
                .unwrap_or(0.0);
            return Err(format!(
                "Incomplete board health recording: {}/{} samples, {}% coverage, max gap {} s",
                samples.len(),
                expected,
                serde_json::to_string(&pct).unwrap_or_else(|_| pct.to_string()),
                serde_json::to_string(&gap).unwrap_or_else(|_| gap.to_string())
            ));
        }
        let mut text = String::new();
        text.push_str(&columns.join(","));
        text.push('\n');
        for (when, usb, mouse) in &samples {
            text.push_str(&format!("{:.6},{},{}\n", when, usb, mouse));
        }
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(output)
            .map_err(|error| error.to_string())?;
        file.write_all(text.as_bytes())
            .map_err(|error| error.to_string())?;
        Ok(samples.len())
    })();
    link.close();
    result
}

/// Record passive health with the real monotonic clock.
pub fn record_health(
    output: &Path,
    duration: f64,
    link: &mut dyn HealthLink,
    observer: Option<&mut dyn HealthObserver>,
) -> Result<usize, String> {
    let mut clock = SystemClock::new();
    record_health_with(output, duration, link, observer, &mut clock)
}

/// CLI wrapper for --power-compare VOLTAGE_CSV HEALTH_CSV.
pub fn run_power_compare(voltage: &Path, health: &Path) -> i32 {
    match compare_power(voltage, health) {
        Ok(result) => {
            match serde_json::to_string_pretty(&result) {
                Ok(text) => println!("{}", text),
                Err(error) => {
                    eprintln!("Cannot compare power measurements: {}", error);
                    return 1;
                }
            }
            0
        }
        Err(error) => {
            eprintln!("Cannot compare power measurements: {}", error);
            1
        }
    }
}

/// Dispatch --power-compare from the parsed CLI, when present.
pub fn run_power_command(cli: &crate::cli::Cli) -> Option<i32> {
    if let Some(args) = &cli.power_compare {
        if args.len() == 2 {
            return Some(run_power_compare(&args[0], &args[1]));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::cell::Cell;
    use std::rc::Rc;
    use tempfile::tempdir;

    fn write_csv(path: &Path, text: &str) {
        fs::write(path, text).unwrap();
    }

    fn voltage_text(values: &[(f64, f64)]) -> String {
        let mut text = String::from("seconds,volts\n");
        for (seconds, volts) in values {
            text.push_str(&format!("{}, {}\n", seconds, volts).replace(", ", ","));
        }
        text
    }

    fn health_text(values: &[(f64, i64, i64)]) -> String {
        let mut text = String::from("seconds,usb_disconnects,mouse_disconnects\n");
        for (seconds, usb, mouse) in values {
            text.push_str(&format!("{},{},{}\n", seconds, usb, mouse));
        }
        text
    }

    #[test]
    fn compare_power_classifies_intervals_and_coverage() {
        let folder = tempdir().unwrap();
        let voltage_file = folder.path().join("voltage.csv");
        let health_file = folder.path().join("health.csv");
        let values: Vec<(f64, f64)> = (0..31)
            .filter(|index| !(22..=28).contains(index))
            .map(|index| (index as f64 / 10.0, if index == 9 { 4.65 } else { 5.03 }))
            .collect();
        write_csv(&voltage_file, &voltage_text(&values));
        write_csv(
            &health_file,
            &health_text(&[
                (0.8, 0, 0),
                (1.0, 1, 0),
                (1.2, 1, 0),
                (1.4, 1, 1),
                (2.1, 0, 0),
                (3.0, 0, 1),
            ]),
        );
        let result = compare_power_with(&voltage_file, &health_file, 4.75, 0.1, 0.12).unwrap();
        let events = result["disconnect_intervals"].as_array().unwrap();
        assert_eq!(events.len(), 3);
        let low = &events[0];
        let stable = &events[1];
        let missing = &events[2];
        assert_eq!(low["status"], "low-voltage-sample");
        assert_eq!(low["min_volts"], 4.65);
        assert_eq!(low["usb_disconnects"], 1);
        assert_eq!(
            (low["after_s"].as_f64(), low["by_s"].as_f64()),
            (Some(0.8), Some(1.0))
        );
        assert_eq!(low["voltage_samples"], 4);
        assert_eq!(stable["status"], "no-low-sample");
        assert_eq!(stable["mouse_disconnects"], 1);
        assert_eq!(missing["status"], "insufficient-voltage-coverage");
        assert_eq!(result["counter_resets"], 1);
        assert_eq!(result["health_coverage"]["complete"], false);
        assert_eq!(result["schema_version"], 1);
        assert_eq!(result["voltage_samples"], 24);
        assert_eq!(result["health_samples"], 6);
        assert_eq!(result["min_volts"], 4.65);
        assert_eq!(result["below_limit_samples"], 1);
        assert_eq!(result["limit_v"], 4.75);
        assert_eq!(result["margin_s"], 0.1);
        assert_eq!(result["max_gap_s"], 0.12);

        write_csv(
            &voltage_file,
            &voltage_text(&(0..31).map(|i| (i as f64 / 10.0, 5.0)).collect::<Vec<_>>()),
        );
        write_csv(&health_file, &health_text(&[(0.0, 0, 0), (3.0, 1, 0)]));
        let result = compare_power(&voltage_file, &health_file).unwrap();
        assert_eq!(
            result["disconnect_intervals"][0]["status"],
            "insufficient-health-coverage"
        );
        assert_eq!(result["health_coverage"]["max_gap_s"], 3.0);
        assert_eq!(result["health_coverage"]["complete"], false);

        write_csv(
            &health_file,
            &health_text(&(0..13).map(|i| (i as f64 / 4.0, 0, 0)).collect::<Vec<_>>()),
        );
        assert_eq!(
            compare_power(&voltage_file, &health_file).unwrap()["health_coverage"]["complete"],
            true
        );

        write_csv(
            &health_file,
            &health_text(&(0..3).map(|i| (i as f64 / 4.0, 0, 0)).collect::<Vec<_>>()),
        );
        assert_eq!(
            compare_power(&voltage_file, &health_file).unwrap()["health_coverage"]["complete"],
            false
        );
    }

    #[test]
    fn csv_readers_reject_bad_shapes_times_and_limits() {
        let folder = tempdir().unwrap();
        let voltage_file = folder.path().join("voltage.csv");
        let health_file = folder.path().join("health.csv");
        write_csv(&health_file, &health_text(&[(0.0, 0, 0), (1.0, 0, 0)]));

        write_csv(&voltage_file, "seconds,volts\n0,5\n1,NaN\n");
        assert!(compare_power(&voltage_file, &health_file).is_err());
        write_csv(&voltage_file, "seconds,volts\n0,5\n0,5\n");
        assert!(compare_power(&voltage_file, &health_file).is_err());
        write_csv(&voltage_file, "seconds,volts\n5,5\n6,5\n");
        assert_eq!(
            compare_power(&voltage_file, &health_file).unwrap_err(),
            "the measurement streams do not overlap; verify their relative time origin"
        );
        write_csv(&voltage_file, "seconds,volts\n0,5\n1,31\n");
        assert!(compare_power(&voltage_file, &health_file)
            .unwrap_err()
            .contains("between 0 and 30 V"));
        write_csv(&voltage_file, "seconds,volts\n0,5\n");
        assert!(compare_power(&voltage_file, &health_file)
            .unwrap_err()
            .contains("at least two valid sample rows"));
        write_csv(&voltage_file, "seconds,current\n0,5\n1,5\n");
        assert!(compare_power(&voltage_file, &health_file)
            .unwrap_err()
            .contains("must start with seconds,volts"));
        write_csv(&voltage_file, "seconds,volts\n0,5,9\n1,5\n");
        assert!(compare_power(&voltage_file, &health_file)
            .unwrap_err()
            .contains("unexpected row shape"));
        write_csv(&voltage_file, "seconds,volts\n0,5\n1,5\n");
        write_csv(
            &health_file,
            "seconds,usb_disconnects,mouse_disconnects\n0,-1,0\n1,0,0\n",
        );
        assert!(compare_power(&voltage_file, &health_file)
            .unwrap_err()
            .contains("unsigned 16-bit counters"));

        // UTF-8 BOM and CRLF are accepted like Python's utf-8-sig + csv.reader.
        write_csv(&health_file, "\u{feff}seconds,usb_disconnects,mouse_disconnects\r\n0,0,0\r\n1,0,0\r\n2,0,0\r\n3,0,0\r\n");
        assert_eq!(
            compare_power(&voltage_file, &health_file).unwrap()["health_samples"],
            4
        );

        assert_eq!(
            compare_power_with(&voltage_file, &health_file, 0.0, 0.25, 0.25).unwrap_err(),
            "invalid voltage threshold, margin, or maximum sample gap"
        );
        let big = folder.path().join("big.csv");
        let file = fs::File::create(&big).unwrap();
        file.set_len(MAX_CSV_BYTES + 1).unwrap();
        assert!(compare_power(&big, &health_file)
            .unwrap_err()
            .contains("exceeds 8 MiB"));
        assert!(compare_power(&folder.path().join("missing.csv"), &health_file).is_err());
    }

    #[derive(Clone)]
    struct FakeTime(Rc<Cell<f64>>);

    impl FakeTime {
        fn new() -> Self {
            Self(Rc::new(Cell::new(0.0)))
        }
        fn get(&self) -> f64 {
            self.0.get()
        }
        fn advance(&self, seconds: f64) {
            self.0.set(self.0.get() + seconds);
        }
    }

    impl HealthClock for FakeTime {
        fn monotonic(&self) -> f64 {
            self.get()
        }
        fn sleep(&mut self, seconds: f64) {
            self.advance(seconds);
        }
    }

    struct FakeLink {
        handshake: Value,
        default_stats: Option<Value>,
        stats: VecDeque<Option<Value>>,
        connect_result: bool,
        io_errors: u32,
        read_delay: f64,
        time: FakeTime,
        calls: Vec<String>,
        reads: Vec<u32>,
        closed: bool,
    }

    impl FakeLink {
        fn new(time: &FakeTime, sample: Value) -> Self {
            Self {
                handshake: json!({"ok": true}),
                default_stats: Some(sample),
                stats: VecDeque::new(),
                connect_result: true,
                io_errors: 0,
                read_delay: 0.0,
                time: time.clone(),
                calls: Vec::new(),
                reads: Vec::new(),
                closed: false,
            }
        }
    }

    impl HealthLink for FakeLink {
        fn connect(&mut self) -> bool {
            self.calls.push("connect".into());
            self.connect_result
        }
        fn handshake(&mut self) -> Value {
            self.calls.push("handshake".into());
            self.handshake.clone()
        }
        fn read_stats(&mut self, timeout_ms: u32) -> Option<Value> {
            self.calls.push("read_stats".into());
            self.reads.push(timeout_ms);
            if self.read_delay > 0.0 {
                self.time.advance(self.read_delay);
            }
            if self.stats.is_empty() {
                self.default_stats.clone()
            } else {
                self.stats.pop_front().unwrap()
            }
        }
        fn stats_io_error_count(&self) -> u32 {
            self.io_errors
        }
        fn close(&mut self) {
            self.calls.push("close".into());
            self.closed = true;
        }
    }

    fn healthy_sample() -> Value {
        json!({"trigger_on": false, "state": 0, "usb_disconnects": 1, "mouse_disconnects": 2, "private_raw_fields": "hidden"})
    }

    #[test]
    fn record_health_writes_only_health_counters_and_closes_link() {
        let folder = tempdir().unwrap();
        let output = folder.path().join("health.csv");
        let time = FakeTime::new();
        let mut clock = time.clone();
        let mut link = FakeLink::new(&time, healthy_sample());
        let count = record_health_with(&output, 1.0, &mut link, None, &mut clock).unwrap();
        assert_eq!(count, 4);
        let text = fs::read_to_string(&output).unwrap();
        let mut lines = text.lines();
        assert_eq!(
            lines.next().unwrap(),
            "seconds,usb_disconnects,mouse_disconnects"
        );
        let rows: Vec<&str> = lines.collect();
        assert_eq!(rows.len(), 4);
        assert_eq!(rows[0], "0.000000,1,2");
        assert_eq!(rows[3], "0.750000,1,2");
        assert!(!text.contains("hidden"));
        assert_eq!(time.get(), 1.0);
        assert_eq!(link.reads, vec![300, 200, 200, 200]);
        assert!(link.closed);
        assert_eq!(
            link.calls.iter().filter(|call| *call == "connect").count(),
            1
        );
        assert_eq!(
            link.calls
                .iter()
                .filter(|call| *call == "handshake")
                .count(),
            1
        );
        assert_eq!(link.calls.iter().filter(|call| *call == "close").count(), 1);

        // An armed board is refused before a log is created.
        let armed = folder.path().join("armed.csv");
        let mut armed_link = FakeLink::new(
            &time,
            json!({"trigger_on": true, "state": 0, "usb_disconnects": 0, "mouse_disconnects": 0}),
        );
        let error = record_health_with(&armed, 1.0, &mut armed_link, None, &mut clock).unwrap_err();
        assert!(error.contains("armed, idle"));
        assert!(!armed.exists());
        assert!(armed_link.closed);

        // An existing operator file is never overwritten.
        let before = fs::read_to_string(&output).unwrap();
        let mut existing_link = FakeLink::new(&time, healthy_sample());
        assert!(record_health_with(&output, 1.0, &mut existing_link, None, &mut clock).is_err());
        assert_eq!(fs::read_to_string(&output).unwrap(), before);
    }

    struct RecordingObserver {
        events: Vec<String>,
        fail_start: bool,
        fail_observe: bool,
    }

    impl HealthObserver for RecordingObserver {
        fn start(&mut self, identity: &Value, _link: &mut dyn HealthLink) -> Result<(), String> {
            self.events.push(format!("start:{}", identity["ok"]));
            if self.fail_start {
                Err("unexpected board build".into())
            } else {
                Ok(())
            }
        }
        fn observe(&mut self, elapsed: f64, status: &Value) -> Result<(), String> {
            self.events.push(format!(
                "observe:{:.2}:{}",
                elapsed, status["usb_disconnects"]
            ));
            if self.fail_observe {
                Err("board became armed".into())
            } else {
                Ok(())
            }
        }
        fn finish(&mut self, _link: &mut dyn HealthLink) {
            self.events.push("finish".into());
        }
    }

    #[test]
    fn record_health_calls_the_observer_and_propagates_its_errors() {
        let folder = tempdir().unwrap();
        let time = FakeTime::new();
        let mut clock = time.clone();
        let mut observer = RecordingObserver {
            events: Vec::new(),
            fail_start: false,
            fail_observe: false,
        };
        let output = folder.path().join("observed.csv");
        let mut link = FakeLink::new(&time, healthy_sample());
        assert_eq!(
            record_health_with(&output, 1.0, &mut link, Some(&mut observer), &mut clock).unwrap(),
            4
        );
        assert_eq!(observer.events[0], "start:true");
        assert_eq!(
            observer
                .events
                .iter()
                .filter(|event| event.starts_with("observe:"))
                .count(),
            4
        );
        assert_eq!(observer.events.last().unwrap(), "finish");

        let mut observer = RecordingObserver {
            events: Vec::new(),
            fail_start: true,
            fail_observe: false,
        };
        let mut link = FakeLink::new(&time, healthy_sample());
        let partial = folder.path().join("start-fail.csv");
        assert_eq!(
            record_health_with(&partial, 1.0, &mut link, Some(&mut observer), &mut clock)
                .unwrap_err(),
            "unexpected board build"
        );
        assert!(!partial.exists());
        assert!(link.closed);
        assert!(!observer.events.iter().any(|event| event == "finish"));

        let mut observer = RecordingObserver {
            events: Vec::new(),
            fail_start: false,
            fail_observe: true,
        };
        let mut link = FakeLink::new(&time, healthy_sample());
        let partial = folder.path().join("observe-fail.csv");
        assert_eq!(
            record_health_with(&partial, 1.0, &mut link, Some(&mut observer), &mut clock)
                .unwrap_err(),
            "board became armed"
        );
        assert!(!partial.exists());
        assert!(link.closed);
        assert!(!observer.events.iter().any(|event| event == "finish"));
    }

    #[test]
    fn incomplete_recordings_never_publish_a_csv() {
        let folder = tempdir().unwrap();
        let sample = healthy_sample();
        let time = FakeTime::new();
        let mut clock = time.clone();
        for (name, stream) in [
            (
                "loss",
                vec![Some(sample.clone()), Some(sample.clone()), None, None]
                    .into_iter()
                    .cycle()
                    .take(40)
                    .collect::<Vec<_>>(),
            ),
            (
                "gap",
                (0..40)
                    .map(|index| {
                        if (30..33).contains(&index) {
                            None
                        } else {
                            Some(sample.clone())
                        }
                    })
                    .collect::<Vec<_>>(),
            ),
            (
                "early",
                (0..44)
                    .map(|index| {
                        if index < 40 {
                            Some(sample.clone())
                        } else {
                            None
                        }
                    })
                    .collect::<Vec<_>>(),
            ),
        ] {
            let mut link = FakeLink::new(&time, sample.clone());
            link.default_stats = None;
            link.stats = stream.into_iter().collect();
            let duration = (link.stats.len() as f64 / 4.0).max(1.0);
            link.calls.clear();
            let partial = folder.path().join(format!("{}.csv", name));
            let error =
                record_health_with(&partial, duration, &mut link, None, &mut clock).unwrap_err();
            assert!(
                error.contains("Incomplete board health recording"),
                "{}: {}",
                name,
                error
            );
            assert!(!partial.exists(), "{} must not publish a partial CSV", name);
            assert!(link.closed);
        }
        for (name, second) in [
            (
                "busy",
                json!({"trigger_on": true, "state": 0, "usb_disconnects": 1, "mouse_disconnects": 2}),
            ),
            (
                "invalid",
                json!({"trigger_on": false, "state": 0, "usb_disconnects": 1, "mouse_disconnects": -1}),
            ),
        ] {
            let mut link = FakeLink::new(&time, sample.clone());
            link.default_stats = None;
            link.stats = vec![Some(sample.clone()), Some(second)]
                .into_iter()
                .collect();
            let partial = folder.path().join(format!("{}.csv", name));
            let error = record_health_with(&partial, 1.0, &mut link, None, &mut clock).unwrap_err();
            assert!(error.contains(if name == "busy" {
                "armed or busy"
            } else {
                "valid USB Host health counters"
            }));
            assert!(!partial.exists());
            assert!(link.closed);
        }
        // A USB I/O error during a missed reply aborts instead of logging holes.
        let mut link = FakeLink::new(&time, sample.clone());
        link.default_stats = None;
        link.stats = vec![Some(sample.clone()), None, None, None]
            .into_iter()
            .collect();
        link.io_errors = 1;
        let io_error = folder.path().join("io.csv");
        let error = record_health_with(&io_error, 1.0, &mut link, None, &mut clock).unwrap_err();
        assert!(error.contains("USB I/O error"));
        assert!(!io_error.exists());
    }

    #[test]
    fn slow_reads_do_not_accumulate_sampling_drift() {
        let folder = tempdir().unwrap();
        let time = FakeTime::new();
        let mut clock = time.clone();
        let mut link = FakeLink::new(&time, healthy_sample());
        link.read_delay = 0.01;
        let delayed = folder.path().join("delayed.csv");
        assert_eq!(
            record_health_with(&delayed, 10.0, &mut link, None, &mut clock).unwrap(),
            40
        );
        let text = fs::read_to_string(&delayed).unwrap();
        assert_eq!(text.lines().last().unwrap(), "9.760000,1,2");
        assert_eq!(link.reads.len(), 40);
        // The setup read took 10 ms before the clock baseline was taken, just like Python.
        assert!((time.get() - 10.01).abs() < 0.001);
    }

    #[test]
    fn observer_only_fallback_uses_report_and_dropped_columns() {
        let folder = tempdir().unwrap();
        let time = FakeTime::new();
        let mut clock = time.clone();
        let sample = json!({"trigger_on": false, "state": 0, "reports": 5, "dropped": 1});
        let mut link = FakeLink::new(&time, sample.clone());
        let mut observer = RecordingObserver {
            events: Vec::new(),
            fail_start: false,
            fail_observe: false,
        };
        let output = folder.path().join("fallback.csv");
        assert_eq!(
            record_health_with(&output, 1.0, &mut link, Some(&mut observer), &mut clock).unwrap(),
            4
        );
        let text = fs::read_to_string(&output).unwrap();
        assert_eq!(text.lines().next().unwrap(), "seconds,reports,dropped");
        assert!(text.contains("0.000000,5,1"));
        // Without an observer the same board is refused.
        let mut link = FakeLink::new(&time, sample);
        let refused = folder.path().join("refused.csv");
        assert!(
            record_health_with(&refused, 1.0, &mut link, None, &mut clock)
                .unwrap_err()
                .contains("does not report USB Host health counters")
        );
        assert!(!refused.exists());
        assert!(link.closed);
    }

    #[test]
    fn record_health_validates_duration_and_run_power_compare_returns_failure() {
        let folder = tempdir().unwrap();
        let time = FakeTime::new();
        let mut clock = time.clone();
        let mut link = FakeLink::new(&time, healthy_sample());
        let output = folder.path().join("bad-duration.csv");
        assert!(
            record_health_with(&output, 0.5, &mut link, None, &mut clock)
                .unwrap_err()
                .contains("between 1 and 600 seconds")
        );
        assert!(record_health_with(&output, f64::NAN, &mut link, None, &mut clock).is_err());
        assert!(!output.exists());
        assert_eq!(
            run_power_compare(
                &folder.path().join("missing-v.csv"),
                &folder.path().join("missing-h.csv")
            ),
            1
        );
    }
}
