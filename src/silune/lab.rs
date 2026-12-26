//! Device-independent Lab history. Only numeric summaries and normalized
//! coordinates are valid here. Device paths, labels and screen coordinates
//! never belong to this file.
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::io::Read;
use std::path::Path;

const FILE: &str = "lab-reports.json";
const MAX_BYTES: usize = 100_000;
const MAX_REPORTS: usize = 12;
const COUNT: u32 = 1_000_000;
const MAX_MS: u32 = 60_000;
const INVALID: &str = "Проверьте данные Silune Lab.";

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Report {
    created: u64,
    duration: u32,
    moves: u32,
    tied: u32,
    gaps: u32,
    #[serde(deserialize_with = "Option::deserialize")]
    hz: Option<f64>,
    intervals: [Option<f64>; 4],
    bins: [u32; 7],
    buttons: [[u32; 4]; 5],
    wheel: [u32; 4],
    trace: Vec<[u32; 3]>,
}

impl Report {
    fn valid(&self) -> bool {
        self.created <= 8_640_000_000_000_000
            && (1..=MAX_MS).contains(&self.duration)
            && self.moves <= COUNT
            && self.tied <= COUNT
            && self.gaps == self.bins[6]
            && self.hz.is_none_or(|v| v > 0. && v <= COUNT as f64)
            && self.intervals.iter().flatten().all(|&v| v > 0. && v <= 50.)
            && self.bins.iter().chain(&self.wheel).all(|&n| n <= COUNT)
            && self.buttons.iter().all(|&[n, rapid, hold, longest]| {
                n <= COUNT && rapid <= COUNT && hold <= MAX_MS && longest <= MAX_MS
            })
            && self.trace.len() <= 240
            && self
                .trace
                .iter()
                .all(|&[t, x, y]| t <= self.duration && x <= 1000 && y <= 1000)
            && self.trace.windows(2).all(|p| p[0][0] <= p[1][0])
    }
}

fn validate(reports: &[Report]) -> Result<(), String> {
    if reports.len() > MAX_REPORTS
        || reports.iter().enumerate().any(|(i, report)| {
            !report.valid() || reports[..i].iter().any(|old| old.created == report.created)
        })
    {
        return Err(INVALID.into());
    }
    Ok(())
}

pub(super) fn load(dir: &Path) -> Result<Value, String> {
    let file = match std::fs::File::open(dir.join(FILE)) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(json!([])),
        Err(_) => return Err("Не удалось открыть историю Silune Lab.".into()),
    };
    let mut bytes = Vec::new();
    file.take(MAX_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "Не удалось прочитать историю Silune Lab.")?;
    if bytes.len() > MAX_BYTES {
        return Err(INVALID.into());
    }
    let reports: Vec<Report> = serde_json::from_slice(&bytes).map_err(|_| INVALID)?;
    validate(&reports)?;
    Ok(json!(reports))
}

pub(super) fn save(dir: &Path, values: &Value) -> Result<Value, String> {
    let reports = Vec::<Report>::deserialize(values).map_err(|_| INVALID)?;
    validate(&reports)?;
    let bytes = serde_json::to_vec(&reports).map_err(|_| INVALID)?;
    if bytes.len() > MAX_BYTES {
        return Err(INVALID.into());
    }
    crate::config::replace_file(&dir.join(FILE), &bytes)
        .map_err(|_| "Не удалось сохранить историю Silune Lab.")?;
    Ok(json!({"saved":reports.len()}))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn report() -> Value {
        json!({
            "created": 1500, "duration": 1000, "moves": 2, "tied": 0, "gaps": 0, "hz": 1000.0,
            "intervals": [1.0,1.0,1.0,1.0], "bins": [1,0,0,0,0,0,0],
            "buttons": vec![[0,0,0,0]; 5], "wheel": [0,0,0,0], "trace":[[5,0,0],[6,1000,920]]
        })
    }

    #[test]
    fn bounded_numeric_history_round_trips_and_rejects_bad_writes() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        assert_eq!(load(dir).unwrap(), json!([]));
        let good = json!([report()]);
        assert_eq!(save(dir, &good).unwrap()["saved"], 1);
        assert_eq!(load(dir).unwrap(), good);
        for (key, bad) in [
            ("duration", json!(60001)),
            ("moves", json!(-1)),
            ("intervals", json!([1000, null, null, null])),
            ("trace", json!([[1, 2000, 0]])),
            ("trace", json!([[50, 0, 0], [1, 0, 0]])),
            ("trace", json!(vec![[1, 0, 0]; 241])),
            ("path", json!("sensitive")),
            ("bins", json!([])),
        ] {
            let mut item = report();
            item[key] = bad;
            assert!(save(dir, &json!([item])).is_err());
        }
        assert!(save(dir, &json!([report(), report()])).is_err());
        assert_eq!(load(dir).unwrap(), good);
        assert_eq!(save(dir, &json!([])).unwrap()["saved"], 0);
    }

    #[test]
    fn malformed_or_oversized_storage_is_not_reported_as_empty() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join(FILE);
        for bytes in [b"[".to_vec(), vec![b' '; MAX_BYTES + 1]] {
            std::fs::write(&path, &bytes).unwrap();
            assert!(load(tmp.path()).is_err());
            assert_eq!(std::fs::read(&path).unwrap(), bytes);
        }
    }
}
